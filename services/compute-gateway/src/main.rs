//! tz-compute-gateway 入口：代理本机 Ollama/vLLM 的 OpenAI 兼容端点，仅允许所有者设备访问。

use std::sync::Arc;
use std::time::Duration;
use tz_compute_gateway::{parse_device_tokens, ComputeGateway, ComputeGatewayConfig};

#[tokio::main]
async fn main() {
    let _ = tz_telemetry::init_telemetry("tz-compute-gateway");
    let addr = std::env::var("TZ_COMPUTE_HTTP_ADDR").unwrap_or_else(|_| "127.0.0.1:7008".into());
    let owner = std::env::var("TZ_COMPUTE_OWNER").unwrap_or_else(|_| "user-local".into());
    let upstream = std::env::var("TZ_COMPUTE_UPSTREAM").unwrap_or_else(|_| "http://127.0.0.1:11434".into());
    let device_spec = std::env::var("TZ_COMPUTE_DEVICES").unwrap_or_default();
    let devices = match parse_device_tokens(&device_spec) {
        Ok(devices) => devices,
        Err(error) => {
            eprintln!("设备令牌配置错误: {error}");
            std::process::exit(1);
        }
    };
    if devices.is_empty() {
        eprintln!("警告：TZ_COMPUTE_DEVICES 为空，所有请求都会被拒绝（401）");
    }
    let mut config = ComputeGatewayConfig::new(owner, upstream.clone(), devices);
    config.upstream_api_key = std::env::var("TZ_COMPUTE_UPSTREAM_KEY").ok().filter(|key| !key.is_empty());
    config.upstream_timeout = Duration::from_secs(
        std::env::var("TZ_COMPUTE_TIMEOUT_S").ok().and_then(|value| value.parse().ok()).unwrap_or(120),
    );
    let gateway = match ComputeGateway::new(config) {
        Ok(gateway) => Arc::new(gateway),
        Err(error) => {
            eprintln!("初始化算力网关失败: {error}");
            std::process::exit(1);
        }
    };
    let listener = match tokio::net::TcpListener::bind(&addr).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("绑定 {addr} 失败: {error}");
            std::process::exit(1);
        }
    };
    eprintln!("tz-compute-gateway 监听 http://{addr}，上游 {upstream}");
    if let Err(error) = axum::serve(listener, gateway.router()).await {
        eprintln!("算力网关退出: {error}");
    }
}
