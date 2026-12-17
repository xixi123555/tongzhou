//! 本地动作服务后端：把 `tz-action` 动作引擎接到 `tz-gateway` 的 REST/gRPC 网关。
//!
//! 该模式用于本机联调/单机 AI 操作：观测来自 macOS 无障碍树，输入注入走真实
//! `tz-input` 注入器；默认只授予“只看屏幕”，启动时显式指定 `--grant` 才会放开
//! 动作范围，HIGH/CRITICAL 动作仍由 Local Guard 要求审批（当前网关尚未接审批 UI）。
//! 云端多租户的 host↔gateway 通道尚未实现，本后端只服务本机或可信内网。

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tz_action::{ActionEngine, LocalGuard};
use tz_gateway::{EventBus, GatewayBackend, GatewayError};
use tz_guard::{ApprovalDecision, ApprovalEvent, ApprovalStore, GrantTemplate};
use tz_types::tz::action::v1::{ActRequest, ActResult, Observation, ObserveRequest};
use tz_types::tz::event::v1::session_event::Event as SessionEventKind;
use tz_types::tz::event::v1::{
    ActionFinishedEvent, ActionStartedEvent, HandoffReason, HandoffRequestedEvent, SessionEvent,
};
use tz_types::tz::gateway::v1::{
    ApprovalDecision as ProtoApprovalDecision, RequestHandoffRequest, RequestHandoffResponse,
    ResolveApprovalRequest, ResolveApprovalResponse,
};
use tz_types::tz::session::v1::ActorType;

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_millis() as i64).unwrap_or(0)
}

/// 解析授权模板名；无法识别时回落到最保守的“只看屏幕”。
pub fn parse_grant_template(value: &str) -> GrantTemplate {
    match value.trim().to_ascii_lowercase().as_str() {
        "fix-printer" | "fix_printer" => GrantTemplate::FixPrinter,
        "network" => GrantTemplate::Network,
        "full-control" | "full_control" => GrantTemplate::FullControl,
        _ => GrantTemplate::ViewOnly,
    }
}

/// 选择当前平台的观测来源；目前仅 macOS 接入了无障碍树观测。
fn local_observation_provider() -> anyhow::Result<Box<dyn tz_action::ObservationProvider>> {
    #[cfg(target_os = "macos")]
    {
        Ok(Box::new(tz_action::MacAxObservationProvider))
    }
    #[cfg(not(target_os = "macos"))]
    {
        anyhow::bail!("本地动作服务当前只支持 macOS 无障碍树观测（Windows/Linux 待实现）")
    }
}

/// 本地动作服务后端。
pub struct LocalActionBackend {
    engine: Mutex<ActionEngine>,
    approvals: Arc<Mutex<ApprovalStore>>,
    bus: EventBus,
}

impl LocalActionBackend {
    /// 创建本地后端。默认使用“只看屏幕”，必须显式选择更宽授权。
    pub fn new(grant: GrantTemplate) -> anyhow::Result<Self> {
        let mut guard = LocalGuard::new(ActorType::Ai, "local-ai")
            .map_err(|error| anyhow::anyhow!("加载本地策略失败: {error}"))?;
        guard
            .accept_template(grant, now_ms(), "local-user")
            .map_err(|error| anyhow::anyhow!("生成本地授权失败: {error}"))?;
        let provider = local_observation_provider()?;
        let injector =
            tz_input::create_injector().map_err(|error| anyhow::anyhow!("初始化输入注入器失败: {error}"))?;
        let platform = tz_action::SystemPlatformOps;
        let approvals = Arc::new(Mutex::new(ApprovalStore::new()));
        let engine = ActionEngine::new(provider, injector, Box::new(platform), Box::new(guard))
            .with_approval_store(approvals.clone());
        Ok(Self { engine: Mutex::new(engine), approvals, bus: EventBus::new() })
    }

    pub fn event_bus(&self) -> EventBus {
        self.bus.clone()
    }

    /// 处理审批并恢复/拒绝原动作（仅本机调用；REST/gRPC 端点由后续网关接入）。
    pub fn resolve_approval_local(
        &self,
        approval_id: &str,
        decision: ApprovalDecision,
        resolver: &str,
        strong_auth: bool,
    ) -> Result<Option<ActResult>, String> {
        let result = {
            let mut engine = self.engine.lock().unwrap_or_else(|error| error.into_inner());
            engine.resolve_approval(approval_id, decision, resolver, strong_auth, now_ms())?
        };
        self.flush_approval_events();
        Ok(result)
    }

    fn flush_approval_events(&self) {
        let events = {
            let mut approvals = self.approvals.lock().unwrap_or_else(|error| error.into_inner());
            approvals.take_events()
        };
        for event in events {
            let session_event = SessionEvent {
                event: Some(match event {
                    ApprovalEvent::Requested(requested) => SessionEventKind::ApprovalRequested(requested),
                    ApprovalEvent::Resolved(resolved) => SessionEventKind::ApprovalResolved(resolved),
                }),
            };
            self.bus.publish(session_event);
        }
    }
}

fn reason_from_text(text: &str) -> HandoffReason {
    match text.trim().to_ascii_lowercase().as_str() {
        "captcha" | "验证码" => HandoffReason::Captcha,
        "login" | "login_required" | "登录" => HandoffReason::LoginRequired,
        "approval" | "需要批准" => HandoffReason::Approval,
        "stuck" | "卡住" => HandoffReason::Stuck,
        _ => HandoffReason::NeedDecision,
    }
}

impl GatewayBackend for LocalActionBackend {
    fn observe(&mut self, request: ObserveRequest) -> Result<Observation, GatewayError> {
        use tz_types::tz::action::v1::ObserveMode;
        if request.mode != ObserveMode::Unspecified as i32 && request.mode != ObserveMode::UiTree as i32 {
            return Err(GatewayError::InvalidArgument(
                "本地动作服务当前只支持 UI_TREE 观测（视觉/OCR 待实现）".into(),
            ));
        }
        let mut engine = self.engine.lock().unwrap_or_else(|error| error.into_inner());
        engine.observe().map_err(|error| GatewayError::Internal(error.to_string()))
    }

    fn act(&mut self, request: ActRequest) -> Result<ActResult, GatewayError> {
        let action_id = if request.idempotency_key.trim().is_empty() {
            format!("act-{}", now_ms())
        } else {
            request.idempotency_key.clone()
        };
        let action_session_id = request.session_id.clone();
        let started = SessionEvent {
            event: Some(SessionEventKind::ActionStarted(ActionStartedEvent {
                session_id: request.session_id.clone(),
                task_id: request.task_id.clone(),
                step: request.step,
                action_id: action_id.clone(),
                intent: request.intent.clone(),
                actor_type: ActorType::Ai as i32,
                ts_ms: now_ms(),
            })),
        };
        self.bus.publish(started);
        let result = {
            let mut engine = self.engine.lock().unwrap_or_else(|error| error.into_inner());
            engine.act(request)
        };
        let finished = SessionEvent {
            event: Some(SessionEventKind::ActionFinished(ActionFinishedEvent {
                session_id: action_session_id,
                action_id,
                result: Some(result.clone()),
                ts_ms: now_ms(),
            })),
        };
        self.bus.publish(finished);
        self.flush_approval_events();
        Ok(result)
    }

    fn request_handoff(
        &mut self,
        request: RequestHandoffRequest,
    ) -> Result<RequestHandoffResponse, GatewayError> {
        if request.session_id.trim().is_empty() {
            return Err(GatewayError::InvalidArgument("session_id 不能为空".into()));
        }
        let event = SessionEvent {
            event: Some(SessionEventKind::HandoffRequested(HandoffRequestedEvent {
                session_id: request.session_id.clone(),
                reason: reason_from_text(&request.reason) as i32,
                message: request.message,
                screenshot: Vec::new(),
                ts_ms: now_ms(),
            })),
        };
        self.bus.publish(event);
        // 只表示请求已受理并广播；是否有人接手由控制端/审批 UI 决定（尚未实现）。
        Ok(RequestHandoffResponse { accepted: true })
    }

    fn event_bus(&self) -> EventBus {
        self.bus.clone()
    }

    fn list_approvals(&mut self) -> Vec<tz_types::tz::event::v1::ApprovalRequest> {
        let store = self.approvals.lock().unwrap_or_else(|error| error.into_inner());
        store.pending(now_ms()).into_iter().cloned().collect()
    }

    fn resolve_approval(
        &mut self,
        request: ResolveApprovalRequest,
    ) -> Result<ResolveApprovalResponse, GatewayError> {
        let decision = match ProtoApprovalDecision::try_from(request.decision) {
            Ok(ProtoApprovalDecision::Approve) => ApprovalDecision::Approve,
            Ok(ProtoApprovalDecision::Deny) => ApprovalDecision::Deny,
            Ok(ProtoApprovalDecision::ApproveSameKind) => ApprovalDecision::ApproveSameKind,
            _ => return Err(GatewayError::InvalidArgument("审批决定无效".into())),
        };
        let act_result = self
            .resolve_approval_local(&request.approval_id, decision, &request.resolver, request.strong_auth)
            .map_err(|error| {
                if error.contains("找不到") || error.contains("未找到") {
                    GatewayError::NotFound(error)
                } else {
                    GatewayError::InvalidArgument(error)
                }
            })?;
        let approval = {
            let store = self.approvals.lock().unwrap_or_else(|error| error.into_inner());
            store.request(&request.approval_id).cloned()
        };
        Ok(ResolveApprovalResponse { approval, act_result })
    }
}

/// 创建已接入本地动作引擎的网关核心与事件总线。
pub fn build_local_gateway(
    grant: GrantTemplate,
    tokens: Vec<String>,
    qps: f64,
) -> anyhow::Result<(Arc<tz_gateway::GatewayCore>, EventBus)> {
    let backend = LocalActionBackend::new(grant)?;
    let bus = backend.event_bus();
    Ok((Arc::new(tz_gateway::GatewayCore::new(Box::new(backend), tokens, qps)), bus))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_names_are_parsed_conservatively() {
        assert_eq!(parse_grant_template("view-only"), GrantTemplate::ViewOnly);
        assert_eq!(parse_grant_template("FULL-CONTROL"), GrantTemplate::FullControl);
        assert_eq!(parse_grant_template("fix_printer"), GrantTemplate::FixPrinter);
        assert_eq!(parse_grant_template("unknown"), GrantTemplate::ViewOnly);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn local_backend_observes_real_frontmost_application_when_permitted() {
        if !tz_perception::is_trusted() {
            eprintln!("跳过：当前进程没有辅助功能权限");
            return;
        }
        let mut backend = match LocalActionBackend::new(GrantTemplate::ViewOnly) {
            Ok(backend) => backend,
            Err(error) => {
                eprintln!("跳过：无法创建本地输入注入器：{error}");
                return;
            }
        };
        let observation = backend
            .observe(ObserveRequest { session_id: "local-test".into(), ..Default::default() })
            .expect("本地网关 observe 失败");
        assert!(!observation.snapshot_id.is_empty());
        assert!(!observation.compact_text.is_empty());
    }
}
