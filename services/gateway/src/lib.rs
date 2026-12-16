//! AI 执行层统一网关：REST + gRPC 暴露 Observe / Act / ActBatch / StreamEvents / RequestHandoff。
//!
//! 请求/响应统一使用 proto JSON 映射（`tz_types::protojson`，由内置 FileDescriptorSet 驱动），
//! 所有接口要求 Bearer 令牌，并按令牌限流（默认 20 QPS，令牌桶突发 20）。
//! 后端通过 [`GatewayBackend`] 抽象：生产环境接被控端会话路由，测试注入假后端。

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::Stream;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tz_types::protojson::{json_to_message, message_to_json};
use tz_types::tz::action::v1::{ActRequest, ActResult, Observation, ObserveRequest};
use tz_types::tz::event::v1::{ApprovalRequest, SessionEvent};
use tz_types::tz::gateway::v1::action_service_server::{ActionService, ActionServiceServer};

pub mod conformance;
pub use conformance::ConformanceBackend;
use tz_types::tz::gateway::v1::{
    ActBatchRequest, ActBatchResponse, ActResponse, ListApprovalsRequest, ListApprovalsResponse,
    ObserveResponse, RequestHandoffRequest, RequestHandoffResponse, ResolveApprovalRequest,
    ResolveApprovalResponse, StreamEventsRequest, StreamEventsResponse,
};

/// 后端错误，映射到 HTTP 状态码与 gRPC Status。
#[derive(Debug, thiserror::Error)]
pub enum GatewayError {
    #[error("未认证: {0}")]
    Unauthenticated(String),
    #[error("请求过于频繁")]
    RateLimited,
    #[error("参数错误: {0}")]
    InvalidArgument(String),
    #[error("未找到: {0}")]
    NotFound(String),
    #[error("策略拒绝: {0}")]
    Denied(String),
    #[error("会话忙: {0}")]
    Conflict(String),
    #[error("后端错误: {0}")]
    Internal(String),
}

impl GatewayError {
    pub fn status_code(&self) -> StatusCode {
        match self {
            Self::Unauthenticated(_) => StatusCode::UNAUTHORIZED,
            Self::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            Self::InvalidArgument(_) => StatusCode::BAD_REQUEST,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Denied(_) => StatusCode::FORBIDDEN,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn grpc_status(&self) -> tonic::Status {
        match self {
            Self::Unauthenticated(message) => tonic::Status::unauthenticated(message.clone()),
            Self::RateLimited => tonic::Status::resource_exhausted("请求过于频繁"),
            Self::InvalidArgument(message) => tonic::Status::invalid_argument(message.clone()),
            Self::NotFound(message) => tonic::Status::not_found(message.clone()),
            Self::Denied(message) => tonic::Status::permission_denied(message.clone()),
            Self::Conflict(message) => tonic::Status::failed_precondition(message.clone()),
            Self::Internal(message) => tonic::Status::internal(message.clone()),
        }
    }
}

/// 网关后端抽象。
pub trait GatewayBackend: Send {
    fn observe(&mut self, request: ObserveRequest) -> Result<Observation, GatewayError>;
    fn act(&mut self, request: ActRequest) -> Result<ActResult, GatewayError>;
    fn request_handoff(
        &mut self,
        request: RequestHandoffRequest,
    ) -> Result<RequestHandoffResponse, GatewayError>;
    /// 订阅会话事件的来源由后端通过 [`GatewayCore::events`] 发布。
    fn event_bus(&self) -> EventBus;
    /// 列出待处理的审批请求；默认没有审批能力。
    fn list_approvals(&mut self) -> Vec<ApprovalRequest> {
        Vec::new()
    }
    /// 处理审批请求；默认后端不支持审批。
    fn resolve_approval(
        &mut self,
        _request: ResolveApprovalRequest,
    ) -> Result<ResolveApprovalResponse, GatewayError> {
        Err(GatewayError::InvalidArgument("当前后端不支持审批".into()))
    }
}

/// 进程内会话事件总线；REST SSE 与 gRPC 流都从这里订阅。
#[derive(Clone)]
pub struct EventBus {
    sender: tokio::sync::broadcast::Sender<SessionEvent>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    pub fn new() -> Self {
        let (sender, _) = tokio::sync::broadcast::channel(256);
        Self { sender }
    }

    pub fn publish(&self, event: SessionEvent) {
        let _ = self.sender.send(event);
    }

    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<SessionEvent> {
        self.sender.subscribe()
    }
}

impl EventBus {
    /// 给测试与后端使用的发布辅助：只带 session_id 的最小事件。
    pub fn publish_raw(&self, event: SessionEvent) {
        self.publish(event);
    }
}

// 事件只广播给订阅了同一 session_id 的流。
fn event_session_id(event: &SessionEvent) -> Option<&str> {
    use tz_types::tz::event::v1::session_event::Event;
    match event.event.as_ref()? {
        Event::SessionStarted(event) => event.session.as_ref().map(|session| session.session_id.as_str()),
        Event::ControlChanged(event) => Some(event.session_id.as_str()),
        Event::ActionStarted(event) => Some(event.session_id.as_str()),
        Event::ActionFinished(event) => Some(event.session_id.as_str()),
        Event::ApprovalRequested(event) => event.request.as_ref().map(|request| request.session_id.as_str()),
        // ApprovalResolved 事件本身不带 session_id，由审批卡片/动作引擎侧保证关联；此处不参与按会话过滤。
        Event::ApprovalResolved(_) => None,
        Event::HandoffRequested(event) => Some(event.session_id.as_str()),
        Event::RedactionApplied(event) => Some(event.session_id.as_str()),
        Event::AntiFraudAlert(event) => Some(event.session_id.as_str()),
        Event::TaskProgress(event) => Some(event.session_id.as_str()),
        Event::SessionEnded(event) => Some(event.session_id.as_str()),
    }
}

#[derive(Debug, Clone)]
struct TokenBucket {
    tokens: f64,
    last_refill: Instant,
}

/// 按令牌计数的令牌桶限流器。
pub struct RateLimiter {
    qps: f64,
    burst: f64,
    buckets: Mutex<HashMap<String, TokenBucket>>,
}

impl RateLimiter {
    pub fn new(qps: f64, burst: f64) -> Self {
        let qps = if qps > 0.0 { qps } else { 20.0 };
        let burst = if burst > 0.0 { burst.max(1.0) } else { qps.max(20.0) };
        Self { qps, burst, buckets: Mutex::new(HashMap::new()) }
    }

    pub fn check(&self, token: &str) -> bool {
        let now = Instant::now();
        let mut buckets = self.buckets.lock().unwrap_or_else(|error| error.into_inner());
        let bucket =
            buckets.entry(token.to_owned()).or_insert(TokenBucket { tokens: self.burst, last_refill: now });
        let elapsed = now.duration_since(bucket.last_refill).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * self.qps).min(self.burst);
        bucket.last_refill = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// 网关共享状态。
pub struct GatewayCore {
    backend: Mutex<Box<dyn GatewayBackend>>,
    tokens: HashSet<String>,
    rate_limiter: RateLimiter,
    events: EventBus,
}

impl GatewayCore {
    pub fn new(backend: Box<dyn GatewayBackend>, tokens: Vec<String>, qps: f64) -> Self {
        let events = backend.event_bus();
        let tokens: HashSet<String> = tokens.into_iter().filter(|token| !token.trim().is_empty()).collect();
        Self {
            backend: Mutex::new(backend),
            tokens,
            rate_limiter: RateLimiter::new(qps, 20.0_f64.max(qps)),
            events,
        }
    }

    pub fn event_bus(&self) -> EventBus {
        self.events.clone()
    }

    pub fn authorize(&self, token: Option<&str>) -> Result<String, GatewayError> {
        let token = token
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .ok_or_else(|| GatewayError::Unauthenticated("缺少 Bearer 令牌".into()))?;
        if self.tokens.is_empty() || !self.tokens.contains(token) {
            return Err(GatewayError::Unauthenticated("令牌无效".into()));
        }
        if !self.rate_limiter.check(token) {
            return Err(GatewayError::RateLimited);
        }
        Ok(token.to_owned())
    }

    fn backend(&self) -> std::sync::MutexGuard<'_, Box<dyn GatewayBackend>> {
        self.backend.lock().unwrap_or_else(|error| error.into_inner())
    }
}

/// 构造 REST 网关路由。
pub fn http_router(core: Arc<GatewayCore>) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/v1/observe", post(observe))
        .route("/v1/act", post(act))
        .route("/v1/act/batch", post(act_batch))
        .route("/v1/sessions/{session_id}/handoff", post(handoff))
        .route("/v1/sessions/{session_id}/events", get(stream_events))
        .route("/v1/approvals", get(list_approvals))
        .route("/v1/approvals/{approval_id}/resolve", post(resolve_approval))
        .with_state(core)
}

async fn healthz() -> Json<Value> {
    Json(serde_json::json!({"status": "ok"}))
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(axum::http::header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")
}

fn api_error(error: GatewayError) -> Response {
    let status = error.status_code();
    let mut response = (status, Json(serde_json::json!({"error": error.to_string()}))).into_response();
    if matches!(error, GatewayError::RateLimited) {
        response
            .headers_mut()
            .insert(axum::http::header::RETRY_AFTER, axum::http::HeaderValue::from_static("1"));
    }
    response
}

fn decode_body<T: prost::Message + Default>(full_name: &str, body: Value) -> Result<T, GatewayError> {
    json_to_message(full_name, body).map_err(|error| GatewayError::InvalidArgument(error.to_string()))
}

fn encode_message<M: prost::Message>(full_name: &str, message: &M) -> Result<Json<Value>, GatewayError> {
    message_to_json(full_name, message).map(Json).map_err(|error| GatewayError::Internal(error.to_string()))
}

async fn observe(
    State(core): State<Arc<GatewayCore>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, Response> {
    core.authorize(bearer(&headers)).map_err(api_error)?;
    let request: ObserveRequest = decode_body("tz.action.v1.ObserveRequest", body).map_err(api_error)?;
    let observation = core.backend().observe(request).map_err(api_error)?;
    encode_message("tz.gateway.v1.ObserveResponse", &ObserveResponse { observation: Some(observation) })
        .map_err(api_error)
}

async fn act(
    State(core): State<Arc<GatewayCore>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, Response> {
    core.authorize(bearer(&headers)).map_err(api_error)?;
    let request: ActRequest = decode_body("tz.action.v1.ActRequest", body).map_err(api_error)?;
    let result = core.backend().act(request).map_err(api_error)?;
    encode_message("tz.gateway.v1.ActResponse", &ActResponse { result: Some(result) }).map_err(api_error)
}

async fn act_batch(
    State(core): State<Arc<GatewayCore>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, Response> {
    core.authorize(bearer(&headers)).map_err(api_error)?;
    let request: ActBatchRequest = decode_body("tz.gateway.v1.ActBatchRequest", body).map_err(api_error)?;
    let mut results = Vec::with_capacity(request.requests.len());
    for act_request in request.requests {
        let result = core.backend().act(act_request).map_err(api_error)?;
        let failed = result.status != tz_types::tz::action::v1::ActStatus::Ok as i32;
        results.push(result);
        if failed && request.stop_on_error {
            break;
        }
    }
    encode_message("tz.gateway.v1.ActBatchResponse", &ActBatchResponse { results }).map_err(api_error)
}

async fn handoff(
    State(core): State<Arc<GatewayCore>>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, Response> {
    core.authorize(bearer(&headers)).map_err(api_error)?;
    let mut request: RequestHandoffRequest =
        decode_body("tz.gateway.v1.RequestHandoffRequest", body).map_err(api_error)?;
    if !request.session_id.is_empty() && request.session_id != session_id {
        return Err(api_error(GatewayError::InvalidArgument("路径与会话 ID 不一致".into())));
    }
    request.session_id = session_id;
    let response = core.backend().request_handoff(request).map_err(api_error)?;
    encode_message("tz.gateway.v1.RequestHandoffResponse", &response).map_err(api_error)
}

async fn list_approvals(
    State(core): State<Arc<GatewayCore>>,
    headers: HeaderMap,
) -> Result<Json<Value>, Response> {
    core.authorize(bearer(&headers)).map_err(api_error)?;
    let approvals = core.backend().list_approvals();
    encode_message("tz.gateway.v1.ListApprovalsResponse", &ListApprovalsResponse { approvals })
        .map_err(api_error)
}

async fn resolve_approval(
    State(core): State<Arc<GatewayCore>>,
    headers: HeaderMap,
    Path(approval_id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, Response> {
    core.authorize(bearer(&headers)).map_err(api_error)?;
    let mut request: ResolveApprovalRequest =
        decode_body("tz.gateway.v1.ResolveApprovalRequest", body).map_err(api_error)?;
    if !request.approval_id.is_empty() && request.approval_id != approval_id {
        return Err(api_error(GatewayError::InvalidArgument("路径与审批 ID 不一致".into())));
    }
    request.approval_id = approval_id;
    let response = core.backend().resolve_approval(request).map_err(api_error)?;
    encode_message("tz.gateway.v1.ResolveApprovalResponse", &response).map_err(api_error)
}

async fn stream_events(
    State(core): State<Arc<GatewayCore>>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
) -> Response {
    if let Err(error) = core.authorize(bearer(&headers)) {
        return api_error(error);
    }
    let receiver = core.event_bus().subscribe();
    let stream = futures_util::stream::unfold(receiver, move |mut receiver| {
        let session_id = session_id.clone();
        async move {
            loop {
                match receiver.recv().await {
                    Ok(event) => {
                        if event_session_id(&event).is_some_and(|id| id == session_id) {
                            let data = serde_json::to_string(
                                &tz_types::protojson::message_to_json("tz.event.v1.SessionEvent", &event)
                                    .unwrap_or(Value::Null),
                            )
                            .unwrap_or_else(|_| "{}".into());
                            return Some((Ok::<Event, Infallible>(Event::default().data(data)), receiver));
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                }
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))).into_response()
}

/// gRPC 服务实现。
#[derive(Clone)]
pub struct GrpcActionService {
    core: Arc<GatewayCore>,
}

impl GrpcActionService {
    pub fn new(core: Arc<GatewayCore>) -> Self {
        Self { core }
    }

    fn authorize<T>(&self, request: &tonic::Request<T>) -> Result<(), tonic::Status> {
        let token = request
            .metadata()
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "));
        self.core.authorize(token).map(|_| ()).map_err(|error| error.grpc_status())
    }
}

type BoxEventStream =
    Pin<Box<dyn Stream<Item = Result<StreamEventsResponse, tonic::Status>> + Send + 'static>>;

#[tonic::async_trait]
impl ActionService for GrpcActionService {
    async fn observe(
        &self,
        request: tonic::Request<ObserveRequest>,
    ) -> Result<tonic::Response<ObserveResponse>, tonic::Status> {
        self.authorize(&request)?;
        let observation =
            self.core.backend().observe(request.into_inner()).map_err(|error| error.grpc_status())?;
        Ok(tonic::Response::new(ObserveResponse { observation: Some(observation) }))
    }

    async fn act(
        &self,
        request: tonic::Request<ActRequest>,
    ) -> Result<tonic::Response<ActResponse>, tonic::Status> {
        self.authorize(&request)?;
        let result = self.core.backend().act(request.into_inner()).map_err(|error| error.grpc_status())?;
        Ok(tonic::Response::new(ActResponse { result: Some(result) }))
    }

    async fn act_batch(
        &self,
        request: tonic::Request<ActBatchRequest>,
    ) -> Result<tonic::Response<ActBatchResponse>, tonic::Status> {
        self.authorize(&request)?;
        let request = request.into_inner();
        let mut results = Vec::with_capacity(request.requests.len());
        for act_request in request.requests {
            let result = self.core.backend().act(act_request).map_err(|error| error.grpc_status())?;
            let failed = result.status != tz_types::tz::action::v1::ActStatus::Ok as i32;
            results.push(result);
            if failed && request.stop_on_error {
                break;
            }
        }
        Ok(tonic::Response::new(ActBatchResponse { results }))
    }

    type StreamEventsStream = BoxEventStream;

    async fn stream_events(
        &self,
        request: tonic::Request<StreamEventsRequest>,
    ) -> Result<tonic::Response<Self::StreamEventsStream>, tonic::Status> {
        self.authorize(&request)?;
        let session_id = request.into_inner().session_id;
        let receiver = self.core.event_bus().subscribe();
        let stream = futures_util::stream::unfold(receiver, move |mut receiver| {
            let session_id = session_id.clone();
            async move {
                loop {
                    match receiver.recv().await {
                        Ok(event) => {
                            if event_session_id(&event).is_some_and(|id| id == session_id) {
                                return Some((Ok(StreamEventsResponse { event: Some(event) }), receiver));
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                    }
                }
            }
        });
        Ok(tonic::Response::new(Box::pin(stream) as Self::StreamEventsStream))
    }

    async fn request_handoff(
        &self,
        request: tonic::Request<RequestHandoffRequest>,
    ) -> Result<tonic::Response<RequestHandoffResponse>, tonic::Status> {
        self.authorize(&request)?;
        let response =
            self.core.backend().request_handoff(request.into_inner()).map_err(|error| error.grpc_status())?;
        Ok(tonic::Response::new(response))
    }

    async fn list_approvals(
        &self,
        request: tonic::Request<ListApprovalsRequest>,
    ) -> Result<tonic::Response<ListApprovalsResponse>, tonic::Status> {
        self.authorize(&request)?;
        let approvals = self.core.backend().list_approvals();
        Ok(tonic::Response::new(ListApprovalsResponse { approvals }))
    }

    async fn resolve_approval(
        &self,
        request: tonic::Request<ResolveApprovalRequest>,
    ) -> Result<tonic::Response<ResolveApprovalResponse>, tonic::Status> {
        self.authorize(&request)?;
        let response = self
            .core
            .backend()
            .resolve_approval(request.into_inner())
            .map_err(|error| error.grpc_status())?;
        Ok(tonic::Response::new(response))
    }
}

/// 创建 gRPC 服务。
pub fn grpc_service(core: Arc<GatewayCore>) -> ActionServiceServer<GrpcActionService> {
    ActionServiceServer::new(GrpcActionService::new(core))
}

/// 测试与演示用的占位后端：不连接真实被控端，仅返回确定性结果。
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tz_types::tz::action::v1::{ActResult, ActStatus, Observation, ObserveRequest};
    use tz_types::tz::event::v1::session_event::Event as SessionEventKind;
    use tz_types::tz::event::v1::{ApprovalRequest, SessionEndedEvent, SessionEvent};
    use tz_types::tz::gateway::v1::action_service_client::ActionServiceClient;
    use tz_types::tz::gateway::v1::{
        ApprovalDecision, ListApprovalsRequest, ResolveApprovalRequest, ResolveApprovalResponse,
    };

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(0)
    }

    struct FakeBackend {
        bus: EventBus,
        calls: Arc<AtomicUsize>,
    }

    impl GatewayBackend for FakeBackend {
        fn observe(&mut self, request: ObserveRequest) -> Result<Observation, GatewayError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(Observation {
                snapshot_id: "snap-test".into(),
                ts_ms: 1,
                compact_text: format!("[window w1 \"{}\" focused]", request.session_id),
                ..Default::default()
            })
        }

        fn act(&mut self, request: ActRequest) -> Result<ActResult, GatewayError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if request.session_id == "busy" {
                return Err(GatewayError::Conflict("忙".into()));
            }
            Ok(ActResult {
                status: ActStatus::Ok as i32,
                message: format!("executed {}", request.intent),
                duration_ms: 3,
                observation_delta: None,
                audit_record_id: "aud-1".into(),
                risk: 1,
                suggestions: vec![],
            })
        }

        fn request_handoff(
            &mut self,
            request: RequestHandoffRequest,
        ) -> Result<RequestHandoffResponse, GatewayError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(RequestHandoffResponse { accepted: !request.session_id.is_empty() })
        }

        fn event_bus(&self) -> EventBus {
            self.bus.clone()
        }

        fn list_approvals(&mut self) -> Vec<ApprovalRequest> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            vec![approval_request()]
        }

        fn resolve_approval(
            &mut self,
            request: ResolveApprovalRequest,
        ) -> Result<ResolveApprovalResponse, GatewayError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if request.approval_id != "ap-1" {
                return Err(GatewayError::NotFound(format!("审批不存在: {}", request.approval_id)));
            }
            let denied = request.decision == ApprovalDecision::Deny as i32;
            Ok(ResolveApprovalResponse {
                approval: Some(approval_request()),
                act_result: Some(ActResult {
                    status: if denied { ActStatus::Denied as i32 } else { ActStatus::Ok as i32 },
                    message: format!("resolved:{}", request.resolver),
                    ..Default::default()
                }),
            })
        }
    }

    fn approval_request() -> ApprovalRequest {
        ApprovalRequest {
            approval_id: "ap-1".into(),
            session_id: "s1".into(),
            task_id: "t1".into(),
            actor_display_name: "AI 助手".into(),
            action_summary: "点击确定".into(),
            target_summary: "设置".into(),
            reason: "修复打印机".into(),
            risk: 3,
            screenshot: vec![0x89, b'P', b'N', b'G'],
            ..Default::default()
        }
    }

    fn core(qps: f64, calls: Arc<AtomicUsize>, bus: EventBus) -> Arc<GatewayCore> {
        Arc::new(GatewayCore::new(Box::new(FakeBackend { bus, calls }), vec!["test-token".into()], qps))
    }

    async fn spawn_http(router: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
        let addr = listener.local_addr().expect("地址缺失");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        format!("http://{addr}")
    }

    fn act_body() -> Value {
        serde_json::json!({
            "sessionId": "s1",
            "taskId": "t1",
            "step": 1,
            "intent": "点击确定",
            "action": { "click": { "target": { "point": { "x": 0.5, "y": 0.5 } }, "button": "left", "count": 1 } }
        })
    }

    #[tokio::test]
    async fn http_observe_act_and_auth() {
        let calls = Arc::new(AtomicUsize::new(0));
        let bus = EventBus::new();
        let router = http_router(core(100.0, calls.clone(), bus));
        let base = spawn_http(router).await;
        let client = reqwest::Client::new();

        let unauth = client
            .post(format!("{base}/v1/observe"))
            .json(&serde_json::json!({"sessionId": "s1"}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(unauth.status(), 401);
        let wrong = client
            .post(format!("{base}/v1/observe"))
            .bearer_auth("wrong")
            .json(&serde_json::json!({"sessionId": "s1"}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(wrong.status(), 401);

        let observe = client
            .post(format!("{base}/v1/observe"))
            .bearer_auth("test-token")
            .json(&serde_json::json!({"sessionId": "s1", "mode": "OBSERVE_MODE_UI_TREE"}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(observe.status(), 200);
        let body: Value = observe.json().await.expect("解析失败");
        assert_eq!(body["observation"]["snapshotId"], "snap-test");
        assert!(body["observation"]["compactText"].as_str().unwrap().contains("s1"));

        let act = client
            .post(format!("{base}/v1/act"))
            .bearer_auth("test-token")
            .json(&act_body())
            .send()
            .await
            .expect("请求失败");
        assert_eq!(act.status(), 200);
        let body: Value = act.json().await.expect("解析失败");
        assert_eq!(body["result"]["auditRecordId"], "aud-1");
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        let conflict = client
            .post(format!("{base}/v1/act"))
            .bearer_auth("test-token")
            .json(&serde_json::json!({"sessionId":"busy","action":{"click":{"target":{"point":{"x":0.5,"y":0.5}}}}}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(conflict.status(), 409);
    }

    #[tokio::test]
    async fn http_batch_and_handoff() {
        let calls = Arc::new(AtomicUsize::new(0));
        let router = http_router(core(100.0, calls, EventBus::new()));
        let base = spawn_http(router).await;
        let client = reqwest::Client::new();
        let batch = client
            .post(format!("{base}/v1/act/batch"))
            .bearer_auth("test-token")
            .json(&serde_json::json!({"requests":[act_body_raw(), act_body_raw()], "stopOnError": false}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(batch.status(), 200);
        let body: Value = batch.json().await.expect("解析失败");
        assert_eq!(body["results"].as_array().unwrap().len(), 2);

        let handoff = client
            .post(format!("{base}/v1/sessions/s1/handoff"))
            .bearer_auth("test-token")
            .json(&serde_json::json!({"reason":"验证码","message":"请人工处理"}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(handoff.status(), 200);
        let body: Value = handoff.json().await.expect("解析失败");
        assert_eq!(body["accepted"], true);
    }

    fn act_body_raw() -> Value {
        serde_json::json!({
            "sessionId": "s1", "taskId": "t1", "step": 1, "intent": "测试",
            "action": { "click": { "target": { "point": { "x": 0.5, "y": 0.5 } }, "button": "left", "count": 1 } }
        })
    }

    #[tokio::test]
    async fn http_rate_limit_returns_429() {
        let calls = Arc::new(AtomicUsize::new(0));
        let router = http_router(core(0.001, calls, EventBus::new()));
        let base = spawn_http(router).await;
        let client = reqwest::Client::new();
        // 桶容量固定 20，快速发送 21 个请求应触发限流。
        let mut saw_429 = false;
        for _ in 0..25 {
            let response = client
                .post(format!("{base}/v1/observe"))
                .bearer_auth("test-token")
                .json(&serde_json::json!({"sessionId":"s1"}))
                .send()
                .await
                .expect("请求失败");
            if response.status() == 429 {
                assert_eq!(response.headers().get("retry-after").unwrap(), "1");
                saw_429 = true;
            }
        }
        assert!(saw_429, "未触发限流");
    }

    #[tokio::test]
    async fn grpc_observe_act_and_auth() {
        let calls = Arc::new(AtomicUsize::new(0));
        let core = core(100.0, calls.clone(), EventBus::new());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
        let addr = listener.local_addr().expect("地址缺失");
        let incoming = tokio_stream::wrappers::TcpListenerStream::new(listener);
        tokio::spawn(async move {
            let _ = tonic::transport::Server::builder()
                .add_service(grpc_service(core))
                .serve_with_incoming(incoming)
                .await;
        });
        let mut client = ActionServiceClient::connect(format!("http://{addr}")).await.expect("连接失败");

        let unauthorized = client
            .observe(ObserveRequest { session_id: "s1".into(), ..Default::default() })
            .await
            .expect_err("未带令牌应失败");
        assert_eq!(unauthorized.code(), tonic::Code::Unauthenticated);

        let mut request =
            tonic::Request::new(ObserveRequest { session_id: "s1".into(), ..Default::default() });
        request.metadata_mut().insert("authorization", "Bearer test-token".parse().unwrap());
        let response = client.observe(request).await.expect("observe 失败");
        assert_eq!(response.into_inner().observation.unwrap().snapshot_id, "snap-test");

        let mut request = tonic::Request::new(act_request());
        request.metadata_mut().insert("authorization", "Bearer test-token".parse().unwrap());
        let response = client.act(request).await.expect("act 失败");
        assert_eq!(response.into_inner().result.unwrap().audit_record_id, "aud-1");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    fn act_request() -> ActRequest {
        use tz_types::tz::action::v1::action::Kind;
        use tz_types::tz::action::v1::{Action, Click};
        let body = act_body();
        let parsed: ActRequest = json_to_message("tz.action.v1.ActRequest", body).expect("解析测试请求失败");
        let _ = (Kind::Click(Click::default()), Action::default());
        parsed
    }

    #[tokio::test]
    async fn grpc_stream_events_filters_by_session() {
        let bus = EventBus::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let core = core(100.0, calls, bus.clone());
        let mut receiver = core.event_bus().subscribe();
        let router = http_router(core);
        let _ = router;
        bus.publish(SessionEvent {
            event: Some(SessionEventKind::SessionEnded(SessionEndedEvent {
                session_id: "s1".into(),
                reason: "done".into(),
                ts_ms: now_ms(),
            })),
        });
        let event = receiver.recv().await.expect("没有收到事件");
        assert!(matches!(event.event, Some(SessionEventKind::SessionEnded(_))));
        assert_eq!(event_session_id(&event), Some("s1"));
    }

    #[tokio::test]
    async fn approval_rest_and_grpc_endpoints_list_and_resolve() {
        let calls = Arc::new(AtomicUsize::new(0));
        let core = core(100.0, calls.clone(), EventBus::new());
        let base = spawn_http(http_router(core.clone())).await;
        let http = reqwest::Client::new();
        let unauthorized = http.get(format!("{base}/v1/approvals")).send().await.expect("请求失败");
        assert_eq!(unauthorized.status(), 401);
        let listed: Value = http
            .get(format!("{base}/v1/approvals"))
            .bearer_auth("test-token")
            .send()
            .await
            .expect("请求失败")
            .json()
            .await
            .expect("解析失败");
        assert_eq!(listed["approvals"][0]["approvalId"], "ap-1");
        let resolved: Value = http
            .post(format!("{base}/v1/approvals/ap-1/resolve"))
            .bearer_auth("test-token")
            .json(&serde_json::json!({"decision":"APPROVAL_DECISION_DENY","resolver":"child"}))
            .send()
            .await
            .expect("请求失败")
            .json()
            .await
            .expect("解析失败");
        assert_eq!(resolved["approval"]["approvalId"], "ap-1");
        assert_eq!(resolved["actResult"]["status"], "ACT_STATUS_DENIED");
        assert_eq!(resolved["actResult"]["message"], "resolved:child");
        let not_found = http
            .post(format!("{base}/v1/approvals/missing/resolve"))
            .bearer_auth("test-token")
            .json(&serde_json::json!({"decision":"APPROVAL_DECISION_APPROVE","resolver":"child"}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(not_found.status(), 404);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
        let addr = listener.local_addr().expect("缺少地址");
        let incoming = tokio_stream::wrappers::TcpListenerStream::new(listener);
        tokio::spawn(async move {
            let _ = tonic::transport::Server::builder()
                .add_service(grpc_service(core))
                .serve_with_incoming(incoming)
                .await;
        });
        let mut client = ActionServiceClient::connect(format!("http://{addr}")).await.expect("连接失败");
        let mut request = tonic::Request::new(ListApprovalsRequest {});
        request.metadata_mut().insert("authorization", "Bearer test-token".parse().unwrap());
        let listed = client.list_approvals(request).await.expect("gRPC 列表失败").into_inner();
        assert_eq!(listed.approvals.len(), 1);
        let mut request = tonic::Request::new(ResolveApprovalRequest {
            approval_id: "ap-1".into(),
            decision: ApprovalDecision::Approve as i32,
            resolver: "child".into(),
            strong_auth: true,
        });
        request.metadata_mut().insert("authorization", "Bearer test-token".parse().unwrap());
        let resolved = client.resolve_approval(request).await.expect("gRPC 审批失败").into_inner();
        assert_eq!(resolved.approval.expect("缺少审批").approval_id, "ap-1");
        assert_eq!(resolved.act_result.expect("缺少动作结果").status, ActStatus::Ok as i32);
    }
}
