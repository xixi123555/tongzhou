//! 接口一致性测试网关：确定性后端 + REST/gRPC 同端口暴露（B1.2 用）。
//! 环境变量：TZ_CONFORMANCE_HTTP_ADDR（默认 127.0.0.1:18005）、TZ_CONFORMANCE_GRPC_ADDR（默认 127.0.0.1:18006）、
//! TZ_CONFORMANCE_TOKEN（默认 tz-conformance-token）、TZ_CONFORMANCE_QPS（默认 10000）。

use std::sync::Arc;

#[tokio::main]
async fn main() {
    let http_addr = std::env::var("TZ_CONFORMANCE_HTTP_ADDR").unwrap_or_else(|_| "127.0.0.1:18005".into());
    let grpc_addr = std::env::var("TZ_CONFORMANCE_GRPC_ADDR").unwrap_or_else(|_| "127.0.0.1:18006".into());
    let token = std::env::var("TZ_CONFORMANCE_TOKEN")
        .unwrap_or_else(|_| tz_gateway::conformance::CONFORMANCE_TOKEN.into());
    let qps =
        std::env::var("TZ_CONFORMANCE_QPS").ok().and_then(|value| value.parse().ok()).unwrap_or(10_000.0);
    let core = Arc::new(tz_gateway::GatewayCore::new(
        Box::new(tz_gateway::ConformanceBackend::new()),
        vec![token],
        qps,
    ));
    let http_listener = tokio::net::TcpListener::bind(&http_addr).await.expect("绑定 HTTP 端口失败");
    let grpc_listener = tokio::net::TcpListener::bind(&grpc_addr).await.expect("绑定 gRPC 端口失败");
    eprintln!("tz-gateway-conformance REST http://{http_addr} gRPC {grpc_addr}");
    let http = axum::serve(http_listener, tz_gateway::http_router(core.clone()));
    let grpc_incoming = tokio_stream::wrappers::TcpListenerStream::new(grpc_listener);
    let grpc = tonic::transport::Server::builder()
        .add_service(tz_gateway::grpc_service(core))
        .serve_with_incoming(grpc_incoming);
    tokio::select! {
        result = http => { if let Err(error) = result { eprintln!("REST 退出: {error}"); } }
        result = grpc => { if let Err(error) = result { eprintln!("gRPC 退出: {error}"); } }
    }
}
