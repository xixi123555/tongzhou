//! tz-playbook 可执行程序入口（P0 骨架：接入统一可观测性，业务逻辑按阶段实现）。

fn main() {
    let service = tz_playbook::SERVICE_NAME;
    match tz_telemetry::init_telemetry(service) {
        Ok(guard) => {
            tracing::info!(service, "服务入口启动（P0 骨架）");
            if let Err(error) = guard.shutdown() {
                eprintln!("telemetry 关闭失败: {error}");
            }
        }
        Err(error) => eprintln!("telemetry 初始化失败: {error}"),
    }
    let store = tz_playbook::PlaybookStore::new();
    println!(
        "{service}: 已加载 Playbook 存储（{} 条），gRPC/HTTP API 与 pgvector 持久化待接入",
        store.list_playbooks().len()
    );
}
