//! 无界面被控端 + 信令服务集成测试（不建立 WebRTC）：验证访问码校验、占位与会话清理。

use futures_util::{SinkExt, StreamExt};
use prost::Message as _;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tz_host::{probe_signal, HostOptions, HostService};
use tz_signaling::SignalingConfig;
use tz_types::tz::transport::v1::signaling_message::Kind;
use tz_types::tz::transport::v1::QualityPreset;
use tz_types::tz::transport::v1::{ConnectRequest, HostRegister, SessionEnd, SessionOffer, SignalingMessage};

async fn send(
    sink: &mut futures_util::stream::SplitSink<
        tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
        WsMessage,
    >,
    kind: Kind,
) {
    let message = SignalingMessage { kind: Some(kind) };
    sink.send(WsMessage::Binary(message.encode_to_vec().into())).await.expect("发送失败");
}

async fn recv(
    stream: &mut futures_util::stream::SplitStream<
        tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    >,
) -> SignalingMessage {
    let frame = tokio::time::timeout(std::time::Duration::from_secs(5), stream.next())
        .await
        .expect("等待信令超时")
        .expect("信令流结束")
        .expect("读取失败");
    match frame {
        WsMessage::Binary(bytes) => {
            <SignalingMessage as prost::Message>::decode(bytes.as_ref()).expect("解码失败")
        }
        other => panic!("期望二进制帧，收到 {other:?}"),
    }
}

async fn wait_host_online(service: &HostService) {
    for _ in 0..100 {
        if service.snapshot().signal_connected {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("被控端未在时限内上线");
}

#[tokio::test]
async fn host_accepts_matching_code_and_rejects_wrong_code() {
    let server = tz_signaling::bind("127.0.0.1:0".parse().unwrap(), SignalingConfig::default())
        .await
        .expect("启动信令失败");
    let addr = server.addr;
    let service = HostService::start(
        HostOptions {
            device_id: "123456789".to_owned(),
            host_name: "测试主机".to_owned(),
            signal_url: format!("ws://{addr}/ws"),
            access_code: "abc234".to_owned(),
            allow_incoming: true,
            trusted_controller_token_hashes: Vec::new(),
            quality: QualityPreset::Auto,
            force_software: true,
            synthetic: true,
        },
        &tokio::runtime::Handle::current(),
    )
    .expect("启动被控端失败");
    wait_host_online(&service).await;

    let (mut sink, mut stream) = {
        let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.expect("连接失败");
        ws.split()
    };

    // 访问码错误 -> invalid_code
    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "r1".into(),
            device_id: "123456789".into(),
            access_code: "wrong".into(),
            controller_name: "测试".into(),
            controller_token: String::new(),
        }),
    )
    .await;
    match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => {
            assert!(!result.accepted);
            assert_eq!(result.reason, "invalid_code");
        }
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }

    // 访问码正确 -> accepted，带 session_id
    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "r2".into(),
            device_id: "123456789".into(),
            access_code: "abc234".into(),
            controller_name: "测试".into(),
            controller_token: String::new(),
        }),
    )
    .await;
    let session_id = match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => {
            assert!(result.accepted, "拒绝原因: {}", result.reason);
            assert_eq!(result.host_name, "测试主机");
            result.session_id
        }
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    };
    assert!(!session_id.is_empty());
    assert!(service.snapshot().active_session.is_some());

    // 第二个请求在占位期间应收到 busy
    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "r3".into(),
            device_id: "123456789".into(),
            access_code: "abc234".into(),
            controller_name: "第二个".into(),
            controller_token: String::new(),
        }),
    )
    .await;
    match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => {
            assert!(!result.accepted);
            assert_eq!(result.reason, "busy");
        }
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }

    // 发送一个无效 Offer：会话任务失败并回发 SessionEnd，占位被清理。
    send(
        &mut sink,
        Kind::SessionOffer(SessionOffer {
            session_id: session_id.clone(),
            sdp: "invalid sdp".into(),
            controller_name: "测试".into(),
            target_device_id: "123456789".into(),
        }),
    )
    .await;
    let ended = recv(&mut stream).await;
    match ended.kind {
        Some(Kind::SessionEnd(end)) => assert_eq!(end.session_id, session_id),
        other => panic!("期望 SessionEnd，收到 {other:?}"),
    }
    for _ in 0..100 {
        if service.snapshot().active_session.is_none() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(service.snapshot().active_session.is_none());

    // 占位清理后可以再次接受连接；被控端主动断开触发 SessionEnd。
    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "r4".into(),
            device_id: "123456789".into(),
            access_code: "abc234".into(),
            controller_name: "测试".into(),
            controller_token: String::new(),
        }),
    )
    .await;
    let session_id = match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => {
            assert!(result.accepted);
            result.session_id
        }
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    };
    send(&mut sink, Kind::SessionEnd(SessionEnd { session_id, reason: "controller_done".into() })).await;

    // 清理资源：停止被控端与信令服务。
    service.stop();
    server.shutdown();
    server.wait().await;
}

#[tokio::test]
async fn host_registration_requires_nine_digit_device_id() {
    let result = HostService::start(
        HostOptions {
            device_id: "abc".into(),
            host_name: "x".into(),
            signal_url: "ws://127.0.0.1:1/ws".into(),
            access_code: "abc234".into(),
            allow_incoming: true,
            trusted_controller_token_hashes: Vec::new(),
            quality: QualityPreset::Auto,
            force_software: true,
            synthetic: true,
        },
        &tokio::runtime::Handle::current(),
    );
    assert!(result.is_err());
    let _ = HostRegister {
        device_id: String::new(),
        device_token: String::new(),
        name: String::new(),
        protocol_version: 1,
    };
}

#[tokio::test]
async fn emergency_stop_rejects_new_connections_until_local_reset() {
    let server = tz_signaling::bind("127.0.0.1:0".parse().unwrap(), SignalingConfig::default())
        .await
        .expect("启动信令失败");
    let addr = server.addr;
    let service = HostService::start(
        HostOptions {
            device_id: "111222333".to_owned(),
            host_name: "急停测试主机".to_owned(),
            signal_url: format!("ws://{addr}/ws"),
            access_code: "abc234".to_owned(),
            allow_incoming: true,
            trusted_controller_token_hashes: Vec::new(),
            quality: QualityPreset::Auto,
            force_software: true,
            synthetic: true,
        },
        &tokio::runtime::Handle::current(),
    )
    .expect("启动被控端失败");
    wait_host_online(&service).await;
    let (mut sink, mut stream) = {
        let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.expect("连接失败");
        ws.split()
    };

    service.emergency_stop();
    assert!(service.is_emergency_stopped());
    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "stopped-1".into(),
            device_id: "111222333".into(),
            access_code: "abc234".into(),
            controller_name: "测试".into(),
            controller_token: String::new(),
        }),
    )
    .await;
    match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => {
            assert!(!result.accepted);
            assert_eq!(result.reason, "stopped");
        }
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }

    service.reset_emergency_stop();
    assert!(!service.is_emergency_stopped());
    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "resumed-1".into(),
            device_id: "111222333".into(),
            access_code: "abc234".into(),
            controller_name: "测试".into(),
            controller_token: String::new(),
        }),
    )
    .await;
    match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => {
            assert!(result.accepted, "拒绝原因: {}", result.reason);
        }
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }
    service.stop();
    server.shutdown();
    server.wait().await;
}

#[tokio::test]
async fn host_reconnects_after_signal_url_change() {
    let old_server = tz_signaling::bind("127.0.0.1:0".parse().unwrap(), SignalingConfig::default())
        .await
        .expect("启动旧信令失败");
    let new_server = tz_signaling::bind("127.0.0.1:0".parse().unwrap(), SignalingConfig::default())
        .await
        .expect("启动新信令失败");
    let service = HostService::start(
        HostOptions {
            device_id: "333444555".to_owned(),
            host_name: "切换信令测试主机".to_owned(),
            signal_url: format!("ws://{}/ws", old_server.addr),
            access_code: "abc234".to_owned(),
            allow_incoming: true,
            trusted_controller_token_hashes: Vec::new(),
            quality: QualityPreset::Auto,
            force_software: true,
            synthetic: true,
        },
        &tokio::runtime::Handle::current(),
    )
    .expect("启动被控端失败");
    wait_host_online(&service).await;

    let new_url = format!("ws://{}/ws", new_server.addr);
    service.set_signal_url(new_url.clone());
    let mut online = false;
    for _ in 0..100 {
        let snapshot = service.snapshot();
        if snapshot.signal_url == new_url && snapshot.signal_connected {
            online = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(online, "切换中转服务器后未在时限内上线");

    // 通过新服务器发起连接，确认被控端确实已登记到新地址。
    let (mut sink, mut stream) = {
        let (ws, _) = tokio_tungstenite::connect_async(&new_url).await.expect("连接新信令失败");
        ws.split()
    };
    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "switch-1".into(),
            device_id: "333444555".into(),
            access_code: "abc234".into(),
            controller_name: "测试".into(),
            controller_token: String::new(),
        }),
    )
    .await;
    match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => {
            assert!(result.accepted, "拒绝原因: {}", result.reason);
        }
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }

    service.stop();
    old_server.shutdown();
    old_server.wait().await;
    new_server.shutdown();
    new_server.wait().await;
}

#[tokio::test]
async fn trusted_controller_reconnects_without_code_and_can_be_revoked() {
    let server = tz_signaling::bind("127.0.0.1:0".parse().unwrap(), SignalingConfig::default())
        .await
        .expect("启动信令失败");
    let addr = server.addr;
    let service = HostService::start(
        HostOptions {
            device_id: "555666777".to_owned(),
            host_name: "免验证测试主机".to_owned(),
            signal_url: format!("ws://{addr}/ws"),
            access_code: "abc234".to_owned(),
            allow_incoming: true,
            trusted_controller_token_hashes: Vec::new(),
            quality: QualityPreset::Auto,
            force_software: true,
            synthetic: true,
        },
        &tokio::runtime::Handle::current(),
    )
    .expect("启动被控端失败");
    wait_host_online(&service).await;
    let (mut sink, mut stream) = {
        let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.expect("连接失败");
        ws.split()
    };
    let controller_b = "controller-b-installation-token";
    let controller_c = "controller-c-installation-token";

    // 首次连接仍需正确访问码；会话建立后界面应能识别“尚未允许免验证”。
    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "trust-1".into(),
            device_id: "555666777".into(),
            access_code: "abc234".into(),
            controller_name: "电脑B".into(),
            controller_token: controller_b.into(),
        }),
    )
    .await;
    match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => assert!(result.accepted, "拒绝原因: {}", result.reason),
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }
    assert!(!service.snapshot().reconnect_without_verification);

    // 被控端记住本次 B 的令牌摘要；明文令牌和另一台控制端都不能借此免验证。
    let controller_hash = service.active_controller_token_hash().expect("活动控制端应有令牌摘要");
    assert_eq!(controller_hash.len(), 64);
    assert_ne!(controller_hash, controller_b);
    service.set_trusted_controller_token_hashes(vec![controller_hash.clone()]);
    assert!(service.snapshot().reconnect_without_verification);
    service.disconnect_active();
    assert!(service.snapshot().active_session.is_none());

    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "trust-2".into(),
            device_id: "555666777".into(),
            access_code: String::new(),
            controller_name: "电脑B".into(),
            controller_token: controller_b.into(),
        }),
    )
    .await;
    match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => {
            assert!(result.accepted, "可信控制端留空访问码应可直连: {}", result.reason)
        }
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }
    assert!(service.snapshot().reconnect_without_verification);

    // 再次点击“无需再验证”只撤销信任，不打断当前会话。
    service.set_trusted_controller_token_hashes(Vec::new());
    assert!(!service.snapshot().reconnect_without_verification);
    assert!(service.snapshot().active_session.is_some(), "撤销下一次免验证不应断开当前会话");
    service.set_trusted_controller_token_hashes(vec![controller_hash]);
    service.disconnect_active();

    // 本机禁入与急停的优先级高于免验证信任。
    service.set_allow_incoming(false);
    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "trust-disabled".into(),
            device_id: "555666777".into(),
            access_code: String::new(),
            controller_name: "电脑B".into(),
            controller_token: controller_b.into(),
        }),
    )
    .await;
    match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => assert_eq!(result.reason, "disabled"),
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }
    service.set_allow_incoming(true);
    service.emergency_stop();
    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "trust-stopped".into(),
            device_id: "555666777".into(),
            access_code: String::new(),
            controller_name: "电脑B".into(),
            controller_token: controller_b.into(),
        }),
    )
    .await;
    match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => assert_eq!(result.reason, "stopped"),
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }
    service.reset_emergency_stop();

    // 撤销后 B 留空访问码失败，其他控制端即使知道正确访问码也不能冒用 B 的信任。
    service.set_trusted_controller_token_hashes(Vec::new());
    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "trust-3".into(),
            device_id: "555666777".into(),
            access_code: String::new(),
            controller_name: "电脑B".into(),
            controller_token: controller_b.into(),
        }),
    )
    .await;
    match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => assert_eq!(result.reason, "invalid_code"),
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }
    send(
        &mut sink,
        Kind::ConnectRequest(ConnectRequest {
            request_id: "trust-4".into(),
            device_id: "555666777".into(),
            access_code: "abc234".into(),
            controller_name: "电脑C".into(),
            controller_token: controller_c.into(),
        }),
    )
    .await;
    match recv(&mut stream).await.kind {
        Some(Kind::ConnectResult(result)) => assert!(result.accepted, "拒绝原因: {}", result.reason),
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }
    service.disconnect_active();
    assert!(!service.snapshot().reconnect_without_verification);

    service.stop();
    server.shutdown();
    server.wait().await;
}

#[tokio::test]
async fn probe_signal_reports_reachability_without_knocking_host_offline() {
    let server = tz_signaling::bind("127.0.0.1:0".parse().unwrap(), SignalingConfig::default())
        .await
        .expect("启动信令失败");
    let url = format!("ws://{}/ws", server.addr);
    let service = HostService::start(
        HostOptions {
            device_id: "444555666".to_owned(),
            host_name: "探测测试主机".to_owned(),
            signal_url: url.clone(),
            access_code: "abc234".to_owned(),
            allow_incoming: true,
            trusted_controller_token_hashes: Vec::new(),
            quality: QualityPreset::Auto,
            force_software: true,
            synthetic: true,
        },
        &tokio::runtime::Handle::current(),
    )
    .expect("启动被控端失败");
    wait_host_online(&service).await;

    // 服务在跑：探测成功，且不能把常驻信令连接顶掉。
    probe_signal(&url).await.expect("运行中的信令服务应探测成功");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(service.snapshot().signal_connected, "探测后被控端应仍然在线");

    // 服务停掉：探测必须失败，而不是假装连上了。
    server.shutdown();
    server.wait().await;
    assert!(probe_signal(&url).await.is_err(), "服务停止后探测应失败");

    service.stop();
}
