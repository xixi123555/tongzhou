//! tz-orchestrator 可执行程序：任务 REST API（进程内状态，持久化/执行器待接入）。

#[tokio::main]
async fn main() {
    let _ = tz_telemetry::init_telemetry(tz_orchestrator::SERVICE_NAME);
    let addr = std::env::var("TZ_ORCHESTRATOR_HTTP_ADDR").unwrap_or_else(|_| "127.0.0.1:7010".into());
    let listener = match tokio::net::TcpListener::bind(&addr).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("绑定 {addr} 失败: {error}");
            std::process::exit(1);
        }
    };
    eprintln!("tz-orchestrator REST 监听 http://{addr}");
    if let Err(error) =
        axum::serve(listener, tz_orchestrator::http_router(tz_orchestrator::TaskOrchestrator::default()))
            .await
    {
        eprintln!("任务服务退出: {error}");
    }
}
