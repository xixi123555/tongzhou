//! tz-identity gRPC 服务入口；默认监听 0.0.0.0:7003。

use tz_types::tz::identity::v1::identity_service_server::IdentityServiceServer;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let guard = match tz_telemetry::init_telemetry(tz_identity::SERVICE_NAME) {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!("telemetry 初始化失败: {error}");
            None
        }
    };
    let addr = std::env::var("TZ_IDENTITY_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:7003".to_owned())
        .parse::<std::net::SocketAddr>()
        .map_err(|error| anyhow::anyhow!("TZ_IDENTITY_ADDR 不是合法地址: {error}"))?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let local_addr = listener.local_addr()?;
    println!("tz-identity listening on {local_addr}");
    let incoming = tokio_stream::wrappers::TcpListenerStream::new(listener);
    let service = IdentityServiceServer::new(tz_identity::IdentityService::new());
    tonic::transport::Server::builder()
        .add_service(service)
        .serve_with_incoming_shutdown(incoming, async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    if let Some(guard) = guard {
        if let Err(error) = guard.shutdown() {
            eprintln!("telemetry 关闭失败: {error}");
        }
    }
    Ok(())
}
