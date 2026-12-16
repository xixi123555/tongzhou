//! tz-host 可执行程序入口（P0 骨架：接入统一可观测性，采集/输入/会话按 P1 实现）。

fn main() {
    let service = tz_host::SERVICE_NAME;
    match tz_telemetry::init_telemetry(service) {
        Ok(guard) => {
            tracing::info!(service, "被控端入口启动（P0 骨架）");
            if let Err(error) = guard.shutdown() {
                eprintln!("telemetry 关闭失败: {error}");
            }
        }
        Err(error) => eprintln!("telemetry 初始化失败: {error}"),
    }
    println!("{service}: 尚未实现");
}
