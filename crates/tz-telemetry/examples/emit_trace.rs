//! 验证 Rust 侧 OTel 链路：发出一个嵌套 trace 与一组业务指标，然后刷出。
//! 用法：先 `make dev`，再 `cargo run -p tz-telemetry --example emit_trace`。

use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let guard = tz_telemetry::init_telemetry("tz-simulator-rust")?;
    let metrics = tz_telemetry::TzMetrics::new();

    // 根 span 必须在内层块结束时关闭，否则 shutdown 时它还未完成，Tempo 找不到根 span。
    {
        let root = tracing::info_span!(
            "client.connect",
            "tz.component" = "client",
            "session.id" = "sim-rust-1",
            otel.kind = "client"
        );
        let _root_guard = root.enter();
        tracing::info!("模拟客户端发起连接");
        {
            let gateway =
                tracing::info_span!("gateway.route", "tz.component" = "gateway", otel.kind = "server");
            let _gateway_guard = gateway.enter();
            {
                let host =
                    tracing::info_span!("host.session.start", "tz.component" = "host", otel.kind = "server");
                let _host_guard = host.enter();
                tracing::info!("模拟被控端开始会话");
            }
        }
    }

    metrics.record_connect_duration(86.0, "direct");
    metrics.record_e2e_latency(37.5, "LAN");
    metrics.record_session_started("control");
    metrics.record_sessions_active(1);
    metrics.record_video_fps(60.0);
    metrics.record_video_bitrate(4200.0);
    metrics.record_action_duration(24.0, "click");
    metrics.record_action_result("click", "OK");

    // 等待批量处理器与 5 秒周期指标导出完成。
    std::thread::sleep(Duration::from_millis(6500));
    guard.shutdown()?;
    println!("已发送模拟 trace 与指标，请在 Grafana/Tempo 中查看");
    Ok(())
}
