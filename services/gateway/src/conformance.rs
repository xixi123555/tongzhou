//! 接口一致性测试用确定性网关后端（B1.2 / P3-4）：对任意 ActRequest 返回可预测、与
//! 会话无关的结果，供 REST、gRPC、SDK 与 MCP 各形态比对。

use crate::{EventBus, GatewayBackend, GatewayError};
use tz_types::tz::action::v1::{ActRequest, ActResult, ActStatus, Observation, ObserveRequest, RiskLevel};
use tz_types::tz::gateway::v1::{RequestHandoffRequest, RequestHandoffResponse};

/// 默认一致性测试令牌。
pub const CONFORMANCE_TOKEN: &str = "tz-conformance-token";

/// 确定性后端：不访问真实设备，只按请求内容生成稳定结果。
pub struct ConformanceBackend {
    bus: EventBus,
}

impl Default for ConformanceBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl ConformanceBackend {
    pub fn new() -> Self {
        Self { bus: EventBus::new() }
    }
}

impl GatewayBackend for ConformanceBackend {
    fn observe(&mut self, request: ObserveRequest) -> Result<Observation, GatewayError> {
        Ok(Observation {
            snapshot_id: format!("snap-conformance-{}", request.session_id),
            compact_text: format!("[window w1 \"conformance\" focused] session={}", request.session_id),
            ..Default::default()
        })
    }

    fn act(&mut self, request: ActRequest) -> Result<ActResult, GatewayError> {
        Ok(ActResult {
            status: ActStatus::Ok as i32,
            message: format!("conformance:{}", request.intent),
            duration_ms: 0,
            observation_delta: None,
            audit_record_id: format!("aud:{}:{}:{}", request.task_id, request.step, request.intent),
            risk: RiskLevel::Low as i32,
            suggestions: Vec::new(),
        })
    }

    fn request_handoff(
        &mut self,
        request: RequestHandoffRequest,
    ) -> Result<RequestHandoffResponse, GatewayError> {
        Ok(RequestHandoffResponse { accepted: !request.session_id.is_empty() })
    }

    fn event_bus(&self) -> EventBus {
        self.bus.clone()
    }
}
