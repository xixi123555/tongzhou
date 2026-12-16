//! gRPC 集成测试：通过真实 tonic 客户端验证账号、设备、访问码、心跳与扫码登录流程。

use tz_types::tz::identity::v1::identity_service_client::IdentityServiceClient;
use tz_types::tz::identity::v1::identity_service_server::IdentityServiceServer;
use tz_types::tz::identity::v1::{
    BindDeviceRequest, ConfirmQrLoginRequest, CreateQrLoginRequest, DeviceHeartbeatRequest,
    GetDeviceStatusRequest, IssueAccessCodeRequest, ListDevicesRequest, LoginRequest, PollQrLoginRequest,
    QrLoginState, RefreshDeviceCodeRequest, RegisterRequest, VerifyAccessCodeRequest,
    VerifyDeviceTokenRequest,
};

async fn start_server() -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
    let addr = listener.local_addr().expect("地址缺失");
    let incoming = tokio_stream::wrappers::TcpListenerStream::new(listener);
    let service = IdentityServiceServer::new(tz_identity::IdentityService::new());
    let handle = tokio::spawn(async move {
        let _ = tonic::transport::Server::builder().add_service(service).serve_with_incoming(incoming).await;
    });
    (format!("http://{addr}"), handle)
}

#[tokio::test]
async fn account_device_and_access_code_flow_over_grpc() {
    let (endpoint, server) = start_server().await;
    let mut client = IdentityServiceClient::connect(endpoint).await.expect("连接失败");

    let registered = client
        .register(RegisterRequest {
            email: "alice@example.com".into(),
            phone: String::new(),
            password: "password123".into(),
            display_name: "Alice".into(),
        })
        .await
        .expect("注册失败")
        .into_inner()
        .session
        .expect("缺少会话");
    assert_eq!(registered.account.expect("缺少账号").display_name, "Alice");
    let token = registered.access_token;

    let logged_in = client
        .login(LoginRequest { identifier: "alice@example.com".into(), password: "password123".into() })
        .await
        .expect("登录失败")
        .into_inner()
        .session
        .expect("缺少会话");
    assert_eq!(logged_in.account.expect("缺少账号").email, "alice@example.com");

    // 错误密码不能登录。
    assert!(client
        .login(LoginRequest { identifier: "alice@example.com".into(), password: "wrong-password".into() })
        .await
        .is_err());

    let bound = client
        .bind_device(BindDeviceRequest {
            access_token: token.clone(),
            name: "办公室主机".into(),
            host_public_key: "device-public-key".into(),
        })
        .await
        .expect("绑定失败")
        .into_inner();
    let device = bound.device.expect("缺少设备");
    assert_eq!(device.device_id.len(), 9);
    assert!(!device.online);
    let device_id = device.device_id;
    let device_token = bound.device_token;

    // 未心跳前离线，心跳后立即可见在线（满足刷新延迟 ≤3s 的语义要求）。
    let before = client
        .get_device_status(GetDeviceStatusRequest { device_ids: vec![device_id.clone()] })
        .await
        .expect("状态查询失败")
        .into_inner();
    assert!(!before.statuses[0].online);

    let heartbeat = client
        .device_heartbeat(DeviceHeartbeatRequest {
            device_id: device_id.clone(),
            device_token: device_token.clone(),
        })
        .await
        .expect("心跳失败")
        .into_inner();
    assert!(heartbeat.server_ts_ms > 0);

    let after = client
        .get_device_status(GetDeviceStatusRequest { device_ids: vec![device_id.clone()] })
        .await
        .expect("状态查询失败")
        .into_inner();
    assert!(after.statuses[0].online);

    // 设备令牌校验（供信令服务登记被控端使用）。
    let verified = client
        .verify_device_token(VerifyDeviceTokenRequest {
            device_id: device_id.clone(),
            device_token: device_token.clone(),
        })
        .await
        .expect("校验失败")
        .into_inner();
    assert!(verified.valid);
    assert!(
        !client
            .verify_device_token(VerifyDeviceTokenRequest {
                device_id: device_id.clone(),
                device_token: "bad".into(),
            })
            .await
            .expect("校验失败")
            .into_inner()
            .valid
    );

    // 临时访问码单次有效。
    let code = client
        .issue_access_code(IssueAccessCodeRequest {
            access_token: token.clone(),
            device_id: device_id.clone(),
        })
        .await
        .expect("签发失败")
        .into_inner()
        .code
        .expect("缺少访问码");
    assert_eq!(code.code.len(), 6);
    assert!(code.expires_ts_ms > 0);
    let first = client
        .verify_access_code(VerifyAccessCodeRequest { device_id: device_id.clone(), code: code.code.clone() })
        .await
        .expect("校验失败")
        .into_inner();
    assert!(first.valid);
    let second = client
        .verify_access_code(VerifyAccessCodeRequest { device_id: device_id.clone(), code: code.code.clone() })
        .await
        .expect("校验失败")
        .into_inner();
    assert!(!second.valid);
    assert_eq!(second.reason, "used");

    // 设备码刷新后旧设备码失效、设备令牌仍可用。
    let refreshed = client
        .refresh_device_code(RefreshDeviceCodeRequest {
            access_token: token.clone(),
            device_id: device_id.clone(),
        })
        .await
        .expect("刷新失败")
        .into_inner()
        .device
        .expect("缺少设备");
    assert_ne!(refreshed.device_id, device_id);
    let old_verified = client
        .verify_device_token(VerifyDeviceTokenRequest { device_id, device_token: device_token.clone() })
        .await
        .expect("校验失败")
        .into_inner();
    assert!(!old_verified.valid);
    let new_verified = client
        .verify_device_token(VerifyDeviceTokenRequest {
            device_id: refreshed.device_id.clone(),
            device_token,
        })
        .await
        .expect("校验失败")
        .into_inner();
    assert!(new_verified.valid);

    let devices = client
        .list_devices(ListDevicesRequest { access_token: token.clone() })
        .await
        .expect("列表失败")
        .into_inner();
    assert_eq!(devices.devices.len(), 1);
    assert_eq!(devices.devices[0].device_id, refreshed.device_id);

    // 扫码登录：在已登录设备上确认票据，另一端轮询拿到会话。
    let ticket = client
        .create_qr_login(CreateQrLoginRequest {})
        .await
        .expect("创建二维码失败")
        .into_inner()
        .ticket
        .expect("缺少票据");
    assert!(ticket.qr_payload.contains("ticket="));
    let pending = client
        .poll_qr_login(PollQrLoginRequest { ticket: ticket.ticket.clone() })
        .await
        .expect("轮询失败")
        .into_inner();
    assert_eq!(pending.status.expect("缺少状态").state, QrLoginState::Pending as i32);
    let confirmed = client
        .confirm_qr_login(ConfirmQrLoginRequest { ticket: ticket.ticket.clone(), access_token: token })
        .await
        .expect("确认失败")
        .into_inner();
    assert!(confirmed.confirmed);
    let polled = client
        .poll_qr_login(PollQrLoginRequest { ticket: ticket.ticket.clone() })
        .await
        .expect("轮询失败")
        .into_inner()
        .status
        .expect("缺少状态");
    assert_eq!(polled.state, QrLoginState::Confirmed as i32);
    assert!(polled.session.is_some());

    server.abort();
}
