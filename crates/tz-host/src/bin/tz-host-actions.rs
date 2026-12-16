//! tz-host-actions：本机动作服务（REST + gRPC 网关 + 本地动作引擎）。
//!
//! 默认只授予“只看屏幕”授权；如需让 AI 执行动作，显式设置
//! `TZ_HOST_ACTIONS_GRANT=fix-printer|network|full-control`。HIGH/CRITICAL 仍需审批
//! （当前没有审批 UI，因此会被挂起）。默认监听 127.0.0.1:7005/7006，与 tz-gateway 端口一致。

use tz_guard::GrantTemplate;

#[tokio::main]
async fn main() {
    let crash_dir = std::env::var_os("TZ_CRASH_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("remotefuture-crash"));
    tz_release::install_panic_hook(crash_dir);
    let _ = tz_telemetry::init_telemetry("tz-host-actions");
    let http_addr = std::env::var("TZ_HOST_ACTIONS_HTTP_ADDR").unwrap_or_else(|_| "127.0.0.1:7005".into());
    let grpc_addr = std::env::var("TZ_HOST_ACTIONS_GRPC_ADDR").unwrap_or_else(|_| "127.0.0.1:7006".into());
    let token = std::env::var("TZ_HOST_ACTIONS_TOKEN").unwrap_or_else(|_| "tz-local-token".into());
    let qps =
        std::env::var("TZ_HOST_ACTIONS_QPS").ok().and_then(|value| value.parse::<f64>().ok()).unwrap_or(20.0);
    let grant_name = std::env::var("TZ_HOST_ACTIONS_GRANT").unwrap_or_else(|_| "view-only".into());
    let grant = tz_host::local_actions::parse_grant_template(&grant_name);
    if grant != GrantTemplate::ViewOnly {
        eprintln!("注意：本机动作服务已授予 {grant:?}，AI 可通过本机网关观察并操作当前前台应用");
    }
    let (core, _bus) = match tz_host::local_actions::build_local_gateway(grant, vec![token.clone()], qps) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("启动本地动作服务失败: {error}");
            std::process::exit(1);
        }
    };
    let http_listener = match tokio::net::TcpListener::bind(&http_addr).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("绑定 HTTP 端口 {http_addr} 失败: {error}");
            std::process::exit(1);
        }
    };
    let grpc_listener = match tokio::net::TcpListener::bind(&grpc_addr).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("绑定 gRPC 端口 {grpc_addr} 失败: {error}");
            std::process::exit(1);
        }
    };
    eprintln!("tz-host-actions REST 监听 http://{http_addr}（令牌来自 TZ_HOST_ACTIONS_TOKEN）");
    eprintln!("tz-host-actions gRPC 监听 {grpc_addr}，授权 {grant:?}");
    let http = axum::serve(http_listener, tz_gateway::http_router(core.clone()));
    let grpc_incoming = tokio_stream::wrappers::TcpListenerStream::new(grpc_listener);
    let grpc = tonic::transport::Server::builder()
        .add_service(tz_gateway::grpc_service(core))
        .serve_with_incoming(grpc_incoming);
    tokio::select! {
        result = http => { if let Err(error) = result { eprintln!("REST 服务退出: {error}"); } }
        result = grpc => { if let Err(error) = result { eprintln!("gRPC 服务退出: {error}"); } }
    }
}
