//! 实施方案 P0-5 要求的会话与动作指标。
//!
//! 指标名使用点号（OTel 约定），Prometheus 导出时转换为下划线；
//! 名称与 `deploy/grafana/dashboards/tz-overview.json` 一一对应。

use opentelemetry::metrics::{Counter, Gauge, Histogram, Meter};
use opentelemetry::{global, KeyValue};

/// 一组预置的 remoteFuture 业务指标。
pub struct TzMetrics {
    session_started: Counter<u64>,
    sessions_active: Gauge<i64>,
    connect_duration: Histogram<f64>,
    e2e_latency: Histogram<f64>,
    video_fps: Gauge<f64>,
    video_bitrate: Gauge<f64>,
    action_duration: Histogram<f64>,
    actions_total: Counter<u64>,
}

impl Default for TzMetrics {
    fn default() -> Self {
        Self::new()
    }
}

impl TzMetrics {
    /// 从全局 MeterProvider 创建指标；未初始化 telemetry 时使用 noop provider。
    pub fn new() -> Self {
        let meter: Meter = global::meter("tz");
        Self {
            session_started: meter
                .u64_counter("tz.sessions.started")
                .with_description("创建的会话总数")
                .build(),
            sessions_active: meter.i64_gauge("tz.sessions.active").with_description("当前活跃会话数").build(),
            connect_duration: meter
                .f64_histogram("tz.connect.duration")
                .with_description("点击连接到出画面的耗时（毫秒）")
                .build(),
            e2e_latency: meter
                .f64_histogram("tz.latency.end_to_end")
                .with_description("端到端画面延迟（毫秒）")
                .build(),
            video_fps: meter.f64_gauge("tz.video.fps").with_description("当前视频帧率（fps）").build(),
            video_bitrate: meter
                .f64_gauge("tz.video.bitrate")
                .with_description("当前视频码率（kbps）")
                .build(),
            action_duration: meter
                .f64_histogram("tz.action.duration")
                .with_description("动作下发到注入完成耗时（毫秒）")
                .build(),
            actions_total: meter
                .u64_counter("tz.actions")
                .with_description("动作执行总数，按结果分类")
                .build(),
        }
    }

    /// 记录一次会话创建。
    pub fn record_session_started(&self, mode: &str) {
        self.session_started.add(1, &[KeyValue::new("mode", mode.to_owned())]);
    }

    /// 记录当前活跃会话数。
    pub fn record_sessions_active(&self, count: i64) {
        self.sessions_active.record(count, &[]);
    }

    /// 记录一次连接耗时；`path` 为 direct 或 relay。
    pub fn record_connect_duration(&self, ms: f64, path: &str) {
        self.connect_duration.record(ms, &[KeyValue::new("path", path.to_owned())]);
    }

    /// 记录端到端延迟；`profile` 为网络配置名。
    pub fn record_e2e_latency(&self, ms: f64, profile: &str) {
        self.e2e_latency.record(ms, &[KeyValue::new("profile", profile.to_owned())]);
    }

    /// 记录视频帧率。
    pub fn record_video_fps(&self, fps: f64) {
        self.video_fps.record(fps, &[]);
    }

    /// 记录视频码率（kbps）。
    pub fn record_video_bitrate(&self, kbps: f64) {
        self.video_bitrate.record(kbps, &[]);
    }

    /// 记录一次动作耗时；`kind` 为动作类型。
    pub fn record_action_duration(&self, ms: f64, kind: &str) {
        self.action_duration.record(ms, &[KeyValue::new("kind", kind.to_owned())]);
    }

    /// 记录一次动作结果；`status` 为 ActStatus 名称。
    pub fn record_action_result(&self, kind: &str, status: &str) {
        self.actions_total
            .add(1, &[KeyValue::new("kind", kind.to_owned()), KeyValue::new("status", status.to_owned())]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_can_be_constructed_and_recorded_without_provider() {
        let metrics = TzMetrics::new();
        metrics.record_session_started("control");
        metrics.record_sessions_active(1);
        metrics.record_connect_duration(42.0, "direct");
        metrics.record_e2e_latency(37.5, "LAN");
        metrics.record_video_fps(60.0);
        metrics.record_video_bitrate(4200.0);
        metrics.record_action_duration(12.0, "click");
        metrics.record_action_result("click", "OK");
    }
}
