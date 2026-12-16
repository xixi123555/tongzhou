//! tz-orchestrator 可执行程序入口（P0 骨架：接入统一可观测性，业务逻辑按阶段实现）。

fn main() {
    let service = tz_orchestrator::SERVICE_NAME;
    match tz_telemetry::init_telemetry(service) {
        Ok(guard) => {
            tracing::info!(service, "服务入口启动（P0 骨架）");
            if let Err(error) = guard.shutdown() {
                eprintln!("telemetry 关闭失败: {error}");
            }
        }
        Err(error) => eprintln!("telemetry 初始化失败: {error}"),
    }
    let orchestrator = tz_orchestrator::TaskOrchestrator::default();
    println!(
        "{service}: 已加载任务编排状态机（{} 个任务），待接入执行器/通知/持久化",
        orchestrator.tasks().len()
    );
}
