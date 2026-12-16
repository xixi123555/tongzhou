//! 统一可观测性接入：OpenTelemetry trace + metrics 与 JSON 日志。
//!
//! 所有 Rust 服务与 `tz-host` 通过 [`init_telemetry`] 接入，默认把 OTLP 发送到
//! `http://127.0.0.1:4318`（可用 `OTEL_EXPORTER_OTLP_ENDPOINT` 覆盖），
//! 由本地 docker-compose 中的 OTel Collector 转发到 Tempo 与 Prometheus。

mod metrics;

use opentelemetry::trace::TracerProvider as _;
use opentelemetry::{global, KeyValue};
use opentelemetry_otlp::{MetricExporter, SpanExporter, WithExportConfig};
use opentelemetry_sdk::metrics::{PeriodicReader, SdkMeterProvider};
use opentelemetry_sdk::trace::SdkTracerProvider;
use opentelemetry_sdk::Resource;
use std::time::Duration;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

pub use metrics::TzMetrics;

/// 默认 OTLP HTTP 接收地址（OTel Collector）。
pub const DEFAULT_OTLP_ENDPOINT: &str = "http://127.0.0.1:4318";

/// 指标导出周期。开发环境用较短周期，便于在 Grafana 中快速看到变化。
pub const METRICS_EXPORT_INTERVAL: Duration = Duration::from_secs(5);

/// 初始化可观测性失败的原因。
#[derive(Debug, thiserror::Error)]
pub enum TelemetryError {
    /// 无法创建 span 导出器。
    #[error("创建 trace 导出器失败: {0}")]
    SpanExporter(#[source] opentelemetry_otlp::ExporterBuildError),
    /// 无法创建 metric 导出器。
    #[error("创建 metric 导出器失败: {0}")]
    MetricExporter(#[source] opentelemetry_otlp::ExporterBuildError),
    /// 全局 tracing subscriber 已被初始化。
    #[error("全局 tracing subscriber 已被初始化")]
    SubscriberAlreadySet,
    /// provider 关闭时出错。
    #[error("关闭 telemetry provider 失败: {0}")]
    Shutdown(String),
}

/// 持有 provider 的生命周期；退出前调用 [`TelemetryGuard::shutdown`] 刷出缓冲数据。
pub struct TelemetryGuard {
    tracer_provider: SdkTracerProvider,
    meter_provider: SdkMeterProvider,
}

impl TelemetryGuard {
    /// 关闭 provider 并尽量导出剩余数据。返回值忽略也可，失败时数据可能丢失。
    pub fn shutdown(self) -> Result<(), TelemetryError> {
        self.tracer_provider.shutdown().map_err(|error| TelemetryError::Shutdown(error.to_string()))?;
        self.meter_provider.shutdown().map_err(|error| TelemetryError::Shutdown(error.to_string()))?;
        Ok(())
    }
}

/// 归一化 OTLP 基础地址：去掉末尾斜杠。
pub fn normalize_otlp_endpoint(raw: &str) -> String {
    raw.trim_end_matches('/').to_owned()
}

/// 读取 `OTEL_EXPORTER_OTLP_ENDPOINT`，缺省使用 [`DEFAULT_OTLP_ENDPOINT`]。
pub fn otlp_endpoint_from_env() -> String {
    normalize_otlp_endpoint(
        &std::env::var("OTEL_EXPORTER_OTLP_ENDPOINT").unwrap_or_else(|_| DEFAULT_OTLP_ENDPOINT.to_owned()),
    )
}

/// 初始化 OpenTelemetry 与 JSON 日志，服务启动时调用一次。
///
/// 参数 `service_name` 写入资源属性 `service.name`，用于 Tempo 按服务区分 trace。
pub fn init_telemetry(service_name: &str) -> Result<TelemetryGuard, TelemetryError> {
    let base_endpoint = otlp_endpoint_from_env();
    let resource = Resource::builder()
        .with_service_name(service_name.to_owned())
        .with_attribute(KeyValue::new("service.namespace", "remotefuture"))
        .with_attribute(KeyValue::new("service.version", env!("CARGO_PKG_VERSION")))
        .build();

    let span_exporter = SpanExporter::builder()
        .with_http()
        .with_endpoint(format!("{base_endpoint}/v1/traces"))
        .build()
        .map_err(TelemetryError::SpanExporter)?;
    let tracer_provider = SdkTracerProvider::builder()
        .with_resource(resource.clone())
        .with_batch_exporter(span_exporter)
        .build();

    let metric_exporter = MetricExporter::builder()
        .with_http()
        .with_endpoint(format!("{base_endpoint}/v1/metrics"))
        .build()
        .map_err(TelemetryError::MetricExporter)?;
    let reader = PeriodicReader::builder(metric_exporter).with_interval(METRICS_EXPORT_INTERVAL).build();
    let meter_provider = SdkMeterProvider::builder().with_resource(resource).with_reader(reader).build();

    global::set_tracer_provider(tracer_provider.clone());
    global::set_meter_provider(meter_provider.clone());

    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let tracer = tracer_provider.tracer("tz");
    let subscriber = tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().json())
        .with(tracing_opentelemetry::layer().with_tracer(tracer));
    subscriber.try_init().map_err(|_| TelemetryError::SubscriberAlreadySet)?;

    Ok(TelemetryGuard { tracer_provider, meter_provider })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_normalization_removes_trailing_slashes() {
        assert_eq!(normalize_otlp_endpoint("http://collector:4318///"), "http://collector:4318");
        assert_eq!(normalize_otlp_endpoint("http://collector:4318"), "http://collector:4318");
    }
}
