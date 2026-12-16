//! tz-gateway 服务入口：监听 REST 与 gRPC 端口。
//!
//! 当前进程内的后端为开发占位实现（不连接真实被控端）；生产环境需要接入
//! 被控端会话路由后替换 `DevBackend`。

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tz_gateway::{http_router, EventBus, GatewayBackend, GatewayCore, GatewayError};
use tz_types::tz::action::v1::{ActRequest, ActResult, ActStatus, Observation, ObserveRequest};
use tz_types::tz::gateway::v1::{RequestHandoffRequest, RequestHandoffResponse};

struct DevBackend {
    bus: EventBus,
}

impl GatewayBackend for DevBackend {
    fn observe(&mut self, request: ObserveRequest) -> Result<Observation, GatewayError> {
        Ok(Observation {
            snapshot_id: format!("snap-dev-{}", request.session_id),
            ts_ms: now_ms(),
            compact_text: "dev 网关占位观测：尚未接入被控端感知".into(),
            ..Default::default()
        })
    }

    fn act(&mut self, request: ActRequest) -> Result<ActResult, GatewayError> {
        Ok(ActResult {
            status: ActStatus::Denied as i32,
            message: format!("dev 网关未接入被控端动作执行（intent={}）", request.intent),
            audit_record_id: String::new(),
            ..Default::default()
        })
    }

    fn request_handoff(
        &mut self,
        _request: RequestHandoffRequest,
    ) -> Result<RequestHandoffResponse, GatewayError> {
        Ok(RequestHandoffResponse { accepted: false })
    }

    fn event_bus(&self) -> EventBus {
        self.bus.clone()
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_millis() as i64).unwrap_or(0)
}

#[tokio::main]
async fn main() {
    let _ = tz_telemetry::init_telemetry("tz-gateway");
    let http_addr = std::env::var("TZ_GATEWAY_HTTP_ADDR").unwrap_or_else(|_| "127.0.0.1:7005".into());
    let grpc_addr = std::env::var("TZ_GATEWAY_GRPC_ADDR").unwrap_or_else(|_| "127.0.0.1:7006".into());
    let tokens: Vec<String> = std::env::var("TZ_GATEWAY_TOKENS")
        .unwrap_or_else(|_| "tz-dev-token".into())
        .split(',')
        .map(|token| token.trim().to_owned())
        .filter(|token| !token.is_empty())
        .collect();
    let qps =
        std::env::var("TZ_GATEWAY_QPS").ok().and_then(|value| value.parse::<f64>().ok()).unwrap_or(20.0);
    let core = Arc::new(GatewayCore::new(Box::new(DevBackend { bus: EventBus::new() }), tokens, qps));
    let http_listener = tokio::net::TcpListener::bind(&http_addr).await.expect("绑定 HTTP 端口失败");
    eprintln!("tz-gateway REST 监听 http://{http_addr}");
    let grpc_listener = tokio::net::TcpListener::bind(&grpc_addr).await.expect("绑定 gRPC 端口失败");
    eprintln!("tz-gateway gRPC 监听 {grpc_addr}");
    let grpc_incoming = tokio_stream::wrappers::TcpListenerStream::new(grpc_listener);
    let http = axum::serve(http_listener, http_router(core.clone()));
    let grpc = tonic::transport::Server::builder()
        .add_service(tz_gateway::grpc_service(core))
        .serve_with_incoming(grpc_incoming);
    tokio::select! {
        result = http => { if let Err(error) = result { eprintln!("REST 服务退出: {error}"); } }
        result = grpc => { if let Err(error) = result { eprintln!("gRPC 服务退出: {error}"); } }
    }
}
