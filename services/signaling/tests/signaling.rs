//! 信令路由集成测试：真实 WebSocket 连接与 protobuf 二进制帧。

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tz_signaling::SignalingConfig;
use tz_types::tz::transport::v1::signaling_message::Kind;
use tz_types::tz::transport::v1::{
    ConnectRequest, ConnectResult, GetIceRequest, HostHeartbeat, HostRegister, IceServer, SessionAnswer,
    SessionEnd, SessionOffer, SignalingMessage,
};

async fn connect(
    addr: std::net::SocketAddr,
) -> (
    futures_util::stream::SplitSink<
        tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
        WsMessage,
    >,
    futures_util::stream::SplitStream<
        tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    >,
) {
    let (stream, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.expect("连接信令失败");
    stream.split()
}

async fn send(
    sink: &mut futures_util::stream::SplitSink<
        tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
        WsMessage,
    >,
    message: SignalingMessage,
) {
    let bytes = prost::Message::encode_to_vec(&message);
    sink.send(WsMessage::Binary(bytes.into())).await.expect("发送信令失败");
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
        .expect("读取信令失败");
    match frame {
        WsMessage::Binary(bytes) => {
            <SignalingMessage as prost::Message>::decode(bytes.as_ref()).expect("解码信令失败")
        }
        other => panic!("期望二进制帧，收到 {other:?}"),
    }
}

fn message(kind: Kind) -> SignalingMessage {
    SignalingMessage { kind: Some(kind) }
}

#[tokio::test]
async fn routes_host_registration_connect_offer_answer_and_end() {
    let config = SignalingConfig {
        ice_servers: vec![IceServer {
            urls: vec!["stun:stun.example.test:3478".into()],
            username: String::new(),
            credential: String::new(),
        }],
        turn: None,
    };
    let server = tz_signaling::bind("127.0.0.1:0".parse().unwrap(), config).await.expect("启动失败");
    let addr = server.addr;

    // 控制端先请求一个离线设备：应收到 accepted=false / offline。
    let (mut c_sink, mut c_stream) = connect(addr).await;
    send(
        &mut c_sink,
        message(Kind::ConnectRequest(ConnectRequest {
            request_id: "req-offline".into(),
            device_id: "999999999".into(),
            access_code: "abc".into(),
            controller_name: "测试控制端".into(),
            controller_token: String::new(),
        })),
    )
    .await;
    let offline = recv(&mut c_stream).await;
    match offline.kind {
        Some(Kind::ConnectResult(result)) => {
            assert_eq!(result.request_id, "req-offline");
            assert!(!result.accepted);
            assert_eq!(result.reason, "offline");
        }
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }

    // 被控端登记与心跳。
    let (mut h_sink, mut h_stream) = connect(addr).await;
    send(
        &mut h_sink,
        message(Kind::HostRegister(HostRegister {
            device_id: "123456789".into(),
            device_token: String::new(),
            name: "测试被控端".into(),
            protocol_version: 1,
        })),
    )
    .await;
    let registered = recv(&mut h_stream).await;
    match registered.kind {
        Some(Kind::HostRegistered(ok)) => {
            assert_eq!(ok.device_id, "123456789");
            assert_eq!(ok.ice_servers.len(), 1);
            assert_eq!(ok.ice_servers[0].urls[0], "stun:stun.example.test:3478");
            assert!(ok.expires_ts_ms > 0);
        }
        other => panic!("期望 HostRegistered，收到 {other:?}"),
    }
    send(&mut h_sink, message(Kind::HostHeartbeat(HostHeartbeat { ts_ms: 10 }))).await;
    let ack = recv(&mut h_stream).await;
    assert!(matches!(ack.kind, Some(Kind::HostHeartbeatAck(_))));

    // 控制端获取 ICE 配置。
    send(&mut c_sink, message(Kind::GetIce(GetIceRequest {}))).await;
    let ice = recv(&mut c_stream).await;
    assert!(matches!(ice.kind, Some(Kind::IceConfig(config)) if config.ice_servers.len() == 1));

    // 控制端发起连接请求，被控端收到并接受。
    send(
        &mut c_sink,
        message(Kind::ConnectRequest(ConnectRequest {
            request_id: "req-1".into(),
            device_id: "123456789".into(),
            access_code: "abc234".into(),
            controller_name: "林晓".into(),
            controller_token: String::new(),
        })),
    )
    .await;
    let forwarded = recv(&mut h_stream).await;
    match forwarded.kind {
        Some(Kind::ConnectRequest(request)) => {
            assert_eq!(request.request_id, "req-1");
            assert_eq!(request.access_code, "abc234");
        }
        other => panic!("期望 ConnectRequest，收到 {other:?}"),
    }
    send(
        &mut h_sink,
        message(Kind::ConnectResult(ConnectResult {
            request_id: "req-1".into(),
            accepted: true,
            reason: String::new(),
            session_id: "session-1".into(),
            host_name: "测试被控端".into(),
        })),
    )
    .await;
    let result = recv(&mut c_stream).await;
    match result.kind {
        Some(Kind::ConnectResult(result)) => {
            assert!(result.accepted);
            assert_eq!(result.session_id, "session-1");
        }
        other => panic!("期望 ConnectResult，收到 {other:?}"),
    }

    // Offer 路由到被控端，Answer 路由回控制端。
    send(
        &mut c_sink,
        message(Kind::SessionOffer(SessionOffer {
            session_id: "session-1".into(),
            sdp: "v=0 offer".into(),
            controller_name: "林晓".into(),
            target_device_id: "123456789".into(),
        })),
    )
    .await;
    let offer = recv(&mut h_stream).await;
    assert!(matches!(offer.kind, Some(Kind::SessionOffer(offer)) if offer.sdp == "v=0 offer"));

    send(
        &mut h_sink,
        message(Kind::SessionAnswer(SessionAnswer {
            session_id: "session-1".into(),
            sdp: "v=0 answer".into(),
        })),
    )
    .await;
    let answer = recv(&mut c_stream).await;
    assert!(matches!(answer.kind, Some(Kind::SessionAnswer(answer)) if answer.sdp == "v=0 answer"));

    // 被控端结束会话，控制端收到通知。
    send(
        &mut h_sink,
        message(Kind::SessionEnd(SessionEnd { session_id: "session-1".into(), reason: "done".into() })),
    )
    .await;
    let ended = recv(&mut c_stream).await;
    assert!(matches!(ended.kind, Some(Kind::SessionEnd(end)) if end.session_id == "session-1"));

    drop(c_sink);
    drop(h_sink);
    server.shutdown();
    server.wait().await;
}

#[tokio::test]
async fn issues_turn_credentials_when_configured() {
    let turn =
        tz_signaling::TurnConfig::new(vec!["turn:127.0.0.1:3478".into()], "0123456789abcdef".into(), 600)
            .expect("TURN 配置有效");
    let config = SignalingConfig { ice_servers: Vec::new(), turn: Some(turn) };
    let server = tz_signaling::bind("127.0.0.1:0".parse().unwrap(), config).await.expect("启动失败");
    let (mut sink, mut stream) = connect(server.addr).await;
    send(&mut sink, message(Kind::GetIce(GetIceRequest {}))).await;
    let response = recv(&mut stream).await;
    match response.kind {
        Some(Kind::IceConfig(config)) => {
            assert_eq!(config.ice_servers.len(), 1);
            let credential = &config.ice_servers[0];
            assert_eq!(credential.urls, vec!["turn:127.0.0.1:3478"]);
            assert!(credential.username.contains(':'));
            assert!(!credential.credential.is_empty());
        }
        other => panic!("期望 IceConfig，收到 {other:?}"),
    }
    server.shutdown();
    server.wait().await;
}
