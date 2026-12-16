//! MCP Server（stdio + HTTP JSON-RPC）：把网关 ActionService 暴露为 MCP 工具与资源。
//!
//! 工具：`tz_list_devices`、`tz_start_session`、`tz_observe`、`tz_act`、`tz_wait_for`、
//! `tz_request_handoff`、`tz_transfer_file`、`tz_end_session`；资源模板：
//! `tz://session/{id}/timeline` 与 `tz://session/{id}/screenshot`。
//! 工具参数与结果中的业务对象统一使用 proto JSON（由 `tz_types::protojson` 转换）。

use async_trait::async_trait;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine as _;
use prost::Message;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tz_types::protojson::{json_to_message, message_to_json};
use tz_types::tz::action::v1::{
    action, ActRequest, ActResult, Action, FileTransfer, Observation, ObserveRequest, WaitCondition, WaitFor,
};
use tz_types::tz::gateway::v1::{
    ActResponse, ObserveResponse, RequestHandoffRequest, RequestHandoffResponse,
};

/// MCP 后端抽象（工具执行）。
#[async_trait]
pub trait McpBackend: Send + Sync {
    async fn observe(&self, request: ObserveRequest) -> Result<Observation, String>;
    async fn act(&self, request: ActRequest) -> Result<ActResult, String>;
    async fn request_handoff(&self, request: RequestHandoffRequest)
        -> Result<RequestHandoffResponse, String>;
}

/// 通过 REST 网关执行工具的 HTTP 后端。
pub struct GatewayHttpBackend {
    base_url: String,
    token: String,
    client: reqwest::Client,
}

impl GatewayHttpBackend {
    pub fn new(base_url: impl Into<String>, token: impl Into<String>) -> Result<Self, reqwest::Error> {
        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            token: token.into(),
            client: reqwest::Client::builder().timeout(std::time::Duration::from_secs(120)).build()?,
        })
    }

    async fn post_json(&self, path: &str, body: Value) -> Result<Value, String> {
        let response = self
            .client
            .post(format!("{}{}", self.base_url, path))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .map_err(|error| error.to_string())?;
        let status = response.status();
        let text = response.text().await.map_err(|error| error.to_string())?;
        if !status.is_success() {
            return Err(format!("网关错误（HTTP {}）: {text}", status.as_u16()));
        }
        let value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        Ok(value)
    }
}

#[async_trait]
impl McpBackend for GatewayHttpBackend {
    async fn observe(&self, request: ObserveRequest) -> Result<Observation, String> {
        let body =
            message_to_json("tz.action.v1.ObserveRequest", &request).map_err(|error| error.to_string())?;
        let response = self.post_json("/v1/observe", body).await?;
        let parsed: ObserveResponse =
            json_to_message("tz.gateway.v1.ObserveResponse", response).map_err(|error| error.to_string())?;
        parsed.observation.ok_or_else(|| "网关响应缺少 observation".into())
    }

    async fn act(&self, request: ActRequest) -> Result<ActResult, String> {
        let body = message_to_json("tz.action.v1.ActRequest", &request).map_err(|error| error.to_string())?;
        let response = self.post_json("/v1/act", body).await?;
        let parsed: ActResponse =
            json_to_message("tz.gateway.v1.ActResponse", response).map_err(|error| error.to_string())?;
        parsed.result.ok_or_else(|| "网关响应缺少 result".into())
    }

    async fn request_handoff(
        &self,
        request: RequestHandoffRequest,
    ) -> Result<RequestHandoffResponse, String> {
        let body = message_to_json("tz.gateway.v1.RequestHandoffRequest", &request)
            .map_err(|error| error.to_string())?;
        let response = self.post_json(&format!("/v1/sessions/{}/handoff", request.session_id), body).await?;
        json_to_message("tz.gateway.v1.RequestHandoffResponse", response).map_err(|error| error.to_string())
    }
}

/// MCP 协议版本。
pub const PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug)]
struct SessionState {
    session_id: String,
    device_id: String,
    started_at_ms: i64,
    ended_at_ms: Option<i64>,
    timeline: Vec<Value>,
    last_snapshot_id: Option<String>,
    screenshot: Vec<u8>,
}

#[derive(Debug, Default)]
struct ServerState {
    next_session: u64,
    sessions: HashMap<String, SessionState>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn act_status_name(value: i32) -> String {
    use tz_types::tz::action::v1::ActStatus;
    match ActStatus::try_from(value) {
        Ok(ActStatus::Unspecified) => "ACT_STATUS_UNSPECIFIED".into(),
        Ok(ActStatus::Ok) => "ACT_STATUS_OK".into(),
        Ok(ActStatus::PreconditionFailed) => "ACT_STATUS_PRECONDITION_FAILED".into(),
        Ok(ActStatus::ExpectationFailed) => "ACT_STATUS_EXPECTATION_FAILED".into(),
        Ok(ActStatus::StaleRef) => "ACT_STATUS_STALE_REF".into(),
        Ok(ActStatus::NotFound) => "ACT_STATUS_NOT_FOUND".into(),
        Ok(ActStatus::Denied) => "ACT_STATUS_DENIED".into(),
        Ok(ActStatus::PendingApproval) => "ACT_STATUS_PENDING_APPROVAL".into(),
        Ok(ActStatus::PreemptedByHuman) => "ACT_STATUS_PREEMPTED_BY_HUMAN".into(),
        Ok(ActStatus::Timeout) => "ACT_STATUS_TIMEOUT".into(),
        Ok(ActStatus::Error) => "ACT_STATUS_ERROR".into(),
        Err(_) => format!("ACT_STATUS_UNKNOWN_{value}"),
    }
}

fn risk_name(value: i32) -> String {
    use tz_types::tz::action::v1::RiskLevel;
    match RiskLevel::try_from(value) {
        Ok(RiskLevel::RiskUnspecified) => "RISK_UNSPECIFIED".into(),
        Ok(RiskLevel::Low) => "LOW".into(),
        Ok(RiskLevel::Medium) => "MEDIUM".into(),
        Ok(RiskLevel::High) => "HIGH".into(),
        Ok(RiskLevel::Critical) => "CRITICAL".into(),
        Err(_) => format!("RISK_UNKNOWN_{value}"),
    }
}

fn local_device_id() -> String {
    std::env::var("TZ_MCP_DEVICE_ID").unwrap_or_else(|_| "local".into())
}

fn local_device_name() -> String {
    std::env::var("TZ_MCP_DEVICE_NAME").unwrap_or_else(|_| "本机".into())
}

fn resource_uri(session_id: &str, suffix: &str) -> String {
    format!("tz://session/{session_id}/{suffix}")
}

fn parse_resource_uri(uri: &str) -> Option<(String, &'static str)> {
    let rest = uri.strip_prefix("tz://session/")?;
    let (session_id, suffix) = rest.split_once('/')?;
    match suffix {
        "timeline" => Some((session_id.to_owned(), "timeline")),
        "screenshot" => Some((session_id.to_owned(), "screenshot")),
        _ => None,
    }
}

/// MCP Server。
pub struct McpServer<B: McpBackend> {
    backend: B,
    state: Mutex<ServerState>,
}

impl<B: McpBackend> McpServer<B> {
    pub fn new(backend: B) -> Self {
        Self { backend, state: Mutex::new(ServerState::default()) }
    }

    /// 工具列表（tools/list 响应中的 tools）。
    pub fn tool_definitions() -> Vec<Value> {
        vec![
            json!({
                "name": "tz_list_devices",
                "description": "列出当前 MCP 可用的被控设备（deviceId、name、online）。tz_start_session 的 deviceId 应来自这里；无参数。",
                "inputSchema": { "type": "object", "properties": {} }
            }),
            json!({
                "name": "tz_start_session",
                "description": "开始一个远程会话并返回 sessionId。当前先调用本工具，再调用 tz_observe/tz_act；常见错误：deviceId 为空时使用本机默认设备。",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "deviceId": { "type": "string", "description": "来自 tz_list_devices 的设备 ID；省略时使用本机默认设备" },
                        "sessionId": { "type": "string", "description": "可选：加入已有会话（例如 WebRTC 会话 ID），便于事件流与 UI 关联；省略时自动生成" }
                    }
                }
            }),
            json!({
                "name": "tz_observe",
                "description": "观测会话当前界面，返回 Observation（snapshot_id/elements/compact_text）。元素 ref 仅在本次 snapshot_id 内有效；常见错误：未先 tz_start_session 会返回 isError，网络失败可由调用方重试。",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "sessionId": { "type": "string" },
                        "mode": { "type": "string", "enum": ["OBSERVE_MODE_UI_TREE", "OBSERVE_MODE_SCREENSHOT", "OBSERVE_MODE_HYBRID", "OBSERVE_MODE_OCR"] },
                        "sinceSnapshotId": { "type": "string" },
                        "maxElements": { "type": "integer" }
                    },
                    "required": ["sessionId"]
                }
            }),
            json!({
                "name": "tz_act",
                "description": "执行一个动作（tz.action.v1.ActRequest 的 proto JSON）。必须先 observe 并用当前 snapshot_id 引用元素；常见错误：STALE_REF 时重新 observe 再按 suggestions 更新 ref；PENDING_APPROVAL 表示等待人工审批；DENIED 表示策略拒绝。",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "sessionId": { "type": "string" },
                        "taskId": { "type": "string" },
                        "step": { "type": "integer" },
                        "idempotencyKey": { "type": "string" },
                        "action": { "type": "object" },
                        "precondition": { "type": "object" },
                        "expect": { "type": "object" },
                        "intent": { "type": "string" },
                        "timeoutMs": { "type": "integer" },
                        "dryRun": { "type": "boolean" }
                    },
                    "required": ["sessionId", "action"]
                }
            }),
            json!({
                "name": "tz_wait_for",
                "description": "等待界面条件成立（tz.action.v1.WaitCondition：elementAppears/elementDisappears/windowTitle/textAppears/textDisappears）。常见错误：condition 格式无效返回参数错误；超时返回非 OK 状态。",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "sessionId": { "type": "string" },
                        "condition": { "type": "object" },
                        "timeoutMs": { "type": "integer", "description": "默认 5000ms" },
                        "intent": { "type": "string" }
                    },
                    "required": ["sessionId", "condition"]
                }
            }),
            json!({
                "name": "tz_request_handoff",
                "description": "请求人工接管（验证码、登录、需要用户决定）。返回 accepted；常见错误：会话不存在或已结束会返回 isError。",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "sessionId": { "type": "string" },
                        "reason": { "type": "string" },
                        "message": { "type": "string" },
                        "taskId": { "type": "string" }
                    },
                    "required": ["sessionId", "reason", "message"]
                }
            }),
            json!({
                "name": "tz_transfer_file",
                "description": "发起文件传输（构造 tz.action.v1.FileTransfer 动作，仍走策略/审批）。需要 direction、localPath、remotePath；常见错误：缺少路径返回参数错误，DENIED/PENDING_APPROVAL 遵循网关结果。",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "sessionId": { "type": "string" },
                        "direction": { "type": "string", "enum": ["upload", "download"] },
                        "localPath": { "type": "string" },
                        "remotePath": { "type": "string" },
                        "fileId": { "type": "string" },
                        "size": { "type": "integer" },
                        "intent": { "type": "string" },
                        "idempotencyKey": { "type": "string" },
                        "dryRun": { "type": "boolean" }
                    },
                    "required": ["sessionId", "direction", "localPath", "remotePath"]
                }
            }),
            json!({
                "name": "tz_end_session",
                "description": "结束会话（幂等），返回事件数量与结束时间；结束后仍可读取 timeline/screenshot 资源，但不能再执行动作。",
                "inputSchema": {
                    "type": "object",
                    "properties": { "sessionId": { "type": "string" } },
                    "required": ["sessionId"]
                }
            }),
        ]
    }

    fn check_active(&self, session_id: &str) -> Result<(), String> {
        let state = self.state.lock().expect("会话状态锁中毒");
        match state.sessions.get(session_id) {
            Some(session) if session.ended_at_ms.is_none() => Ok(()),
            Some(_) => Err(format!("会话已结束，请重新调用 tz_start_session：{session_id}")),
            None => Err(format!("会话不存在，请先调用 tz_start_session：{session_id}")),
        }
    }

    fn record_event(&self, session_id: &str, event: Value) {
        let mut state = self.state.lock().expect("会话状态锁中毒");
        if let Some(session) = state.sessions.get_mut(session_id) {
            session.timeline.push(event);
        }
    }

    fn record_observation(&self, session_id: &str, observation: &Observation) {
        let mut state = self.state.lock().expect("会话状态锁中毒");
        if let Some(session) = state.sessions.get_mut(session_id) {
            session.last_snapshot_id = Some(observation.snapshot_id.clone());
            if !observation.screenshot.is_empty() {
                session.screenshot = observation.screenshot.clone();
            }
            session.timeline.push(json!({
                "tsMs": now_ms(),
                "type": "observe",
                "snapshotId": observation.snapshot_id,
                "windows": observation.windows.len(),
                "elements": observation.elements.len(),
                "compactChars": observation.compact_text.chars().count()
            }));
        }
    }

    fn record_act_result(&self, session_id: &str, kind: &str, result: &ActResult) {
        let mut state = self.state.lock().expect("会话状态锁中毒");
        if let Some(session) = state.sessions.get_mut(session_id) {
            if let Some(delta) = &result.observation_delta {
                session.last_snapshot_id = Some(delta.snapshot_id.clone());
                if !delta.screenshot.is_empty() {
                    session.screenshot = delta.screenshot.clone();
                }
            }
            session.timeline.push(json!({
                "tsMs": now_ms(),
                "type": kind,
                "status": act_status_name(result.status),
                "risk": risk_name(result.risk),
                "message": result.message,
                "auditRecordId": result.audit_record_id,
                "suggestions": result.suggestions
            }));
        }
    }

    fn resources(&self) -> Vec<Value> {
        let state = self.state.lock().expect("会话状态锁中毒");
        let mut resources = Vec::new();
        let mut session_ids: Vec<&String> = state.sessions.keys().collect();
        session_ids.sort();
        for session_id in session_ids {
            let Some(session) = state.sessions.get(session_id) else { continue };
            resources.push(json!({
                "uri": resource_uri(session_id, "timeline"),
                "name": format!("会话 {session_id} 时间线"),
                "mimeType": "application/json",
                "description": format!("设备 {} 的事件时间线", session.device_id)
            }));
            if !session.screenshot.is_empty() {
                resources.push(json!({
                    "uri": resource_uri(session_id, "screenshot"),
                    "name": format!("会话 {session_id} 最新截图"),
                    "mimeType": "image/png"
                }));
            }
        }
        resources
    }

    fn resource_templates() -> Vec<Value> {
        vec![
            json!({
                "uriTemplate": "tz://session/{id}/timeline",
                "name": "会话时间线",
                "mimeType": "application/json",
                "description": "返回会话开始/观测/动作/交接/结束事件"
            }),
            json!({
                "uriTemplate": "tz://session/{id}/screenshot",
                "name": "会话最新截图",
                "mimeType": "image/png",
                "description": "返回最近一次观测或动作结果中的截图像素（base64 blob）"
            }),
        ]
    }

    fn read_resource(&self, uri: &str) -> Result<Value, (i32, String)> {
        let Some((session_id, suffix)) = parse_resource_uri(uri) else {
            return Err((-32002, format!("未知资源 URI: {uri}")));
        };
        let state = self.state.lock().expect("会话状态锁中毒");
        let Some(session) = state.sessions.get(&session_id) else {
            return Err((-32002, format!("会话不存在: {session_id}")));
        };
        if suffix == "timeline" {
            let timeline = json!({
                "sessionId": session.session_id,
                "deviceId": session.device_id,
                "startedAtMs": session.started_at_ms,
                "endedAtMs": session.ended_at_ms,
                "lastSnapshotId": session.last_snapshot_id,
                "events": session.timeline
            });
            let text = serde_json::to_string(&timeline).map_err(|error| (-32603, error.to_string()))?;
            return Ok(json!({
                "contents": [{
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": text
                }]
            }));
        }
        if session.screenshot.is_empty() {
            return Err((-32002, format!("会话 {session_id} 暂无截图，请先调用 tz_observe")));
        }
        let blob = base64::engine::general_purpose::STANDARD.encode(&session.screenshot);
        Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": "image/png",
                "blob": blob
            }]
        }))
    }

    /// 处理一条 JSON-RPC 消息；通知（无 id）返回 None。
    pub async fn handle_message(&self, message: Value) -> Option<Value> {
        let id = message.get("id").cloned();
        let method = message.get("method").and_then(Value::as_str).unwrap_or_default().to_owned();
        if method.starts_with("notifications/") || id.is_none() {
            return None;
        }
        let id = id.unwrap_or(Value::Null);
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
        let result = match method.as_str() {
            "initialize" => Ok(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {}, "resources": { "listChanged": false } },
                "serverInfo": { "name": "remoteFuture", "version": env!("CARGO_PKG_VERSION") }
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": Self::tool_definitions() })),
            "tools/call" => self.call_tool(params).await,
            "resources/list" => Ok(json!({ "resources": self.resources() })),
            "resources/templates/list" => Ok(json!({ "resourceTemplates": Self::resource_templates() })),
            "resources/read" => match params.get("uri").and_then(Value::as_str) {
                Some(uri) => self.read_resource(uri),
                None => Err((-32602, "resources/read 缺少 uri".to_owned())),
            },
            other => Err((-32601, format!("未知方法: {other}"))),
        };
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": code, "message": message }
            }),
        })
    }

    async fn act_and_record(&self, request: ActRequest, kind: &str) -> Value {
        if let Err(message) = self.check_active(&request.session_id) {
            return tool_error(message);
        }
        match self.backend.act(request.clone()).await {
            Ok(result) => {
                self.record_act_result(&request.session_id, kind, &result);
                tool_success(act_response(result))
            }
            Err(error) => tool_error(error),
        }
    }

    async fn call_tool(&self, params: Value) -> Result<Value, (i32, String)> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| (-32602, "tools/call 缺少 name".to_owned()))?;
        let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
        match name {
            "tz_list_devices" => Ok(tool_success(json!({
                "devices": [{
                    "deviceId": local_device_id(),
                    "name": local_device_name(),
                    "online": true
                }]
            }))),
            "tz_start_session" => {
                let device_id = arguments
                    .get("deviceId")
                    .and_then(Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(local_device_id);
                let requested_session_id = arguments
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned);
                let mut state = self.state.lock().expect("会话状态锁中毒");
                let session_id = if let Some(requested) = requested_session_id {
                    if state.sessions.contains_key(&requested) {
                        return Err((-32602, format!("会话已存在，不能重复加入：{requested}")));
                    }
                    requested
                } else {
                    state.next_session += 1;
                    format!("s-{}-{}", state.next_session, now_ms())
                };
                let started_at_ms = now_ms();
                let session = SessionState {
                    session_id: session_id.clone(),
                    device_id: device_id.clone(),
                    started_at_ms,
                    ended_at_ms: None,
                    timeline: vec![json!({
                        "tsMs": started_at_ms,
                        "type": "session_started",
                        "deviceId": device_id
                    })],
                    last_snapshot_id: None,
                    screenshot: Vec::new(),
                };
                state.sessions.insert(session_id.clone(), session);
                Ok(tool_success(json!({
                    "sessionId": session_id,
                    "deviceId": device_id,
                    "startedAtMs": started_at_ms
                })))
            }
            "tz_observe" => {
                let request: ObserveRequest = json_to_message("tz.action.v1.ObserveRequest", arguments)
                    .map_err(|error| (-32602, error.to_string()))?;
                if let Err(message) = self.check_active(&request.session_id) {
                    return Ok(tool_error(message));
                }
                match self.backend.observe(request.clone()).await {
                    Ok(observation) => {
                        self.record_observation(&request.session_id, &observation);
                        Ok(tool_success(observation_response(observation)))
                    }
                    Err(error) => Ok(tool_error(error)),
                }
            }
            "tz_act" => {
                let request: ActRequest = json_to_message("tz.action.v1.ActRequest", arguments)
                    .map_err(|error| (-32602, error.to_string()))?;
                Ok(self.act_and_record(request, "act").await)
            }
            "tz_wait_for" => {
                let session_id = arguments
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| (-32602, "tz_wait_for 缺少 sessionId".to_owned()))?
                    .to_owned();
                let condition_value = arguments
                    .get("condition")
                    .cloned()
                    .ok_or_else(|| (-32602, "tz_wait_for 缺少 condition".to_owned()))?;
                let condition: WaitCondition = json_to_message("tz.action.v1.WaitCondition", condition_value)
                    .map_err(|error| (-32602, format!("condition 格式无效: {error}")))?;
                let timeout_ms = arguments
                    .get("timeoutMs")
                    .and_then(Value::as_u64)
                    .map(|value| value.min(u64::from(u32::MAX)) as u32)
                    .unwrap_or(5_000);
                let request = ActRequest {
                    session_id,
                    intent: arguments
                        .get("intent")
                        .and_then(Value::as_str)
                        .unwrap_or("tz_wait_for")
                        .to_owned(),
                    timeout_ms,
                    action: Some(Action {
                        kind: Some(action::Kind::WaitFor(WaitFor { condition: Some(condition), timeout_ms })),
                    }),
                    ..Default::default()
                };
                Ok(self.act_and_record(request, "wait_for").await)
            }
            "tz_request_handoff" => {
                let request: RequestHandoffRequest =
                    json_to_message("tz.gateway.v1.RequestHandoffRequest", arguments)
                        .map_err(|error| (-32602, error.to_string()))?;
                if let Err(message) = self.check_active(&request.session_id) {
                    return Ok(tool_error(message));
                }
                match self.backend.request_handoff(request.clone()).await {
                    Ok(response) => {
                        self.record_event(
                            &request.session_id,
                            json!({
                                "tsMs": now_ms(),
                                "type": "handoff",
                                "reason": request.reason,
                                "message": request.message,
                                "accepted": response.accepted
                            }),
                        );
                        Ok(tool_success(handoff_response(response)))
                    }
                    Err(error) => Ok(tool_error(error)),
                }
            }
            "tz_transfer_file" => {
                let session_id = arguments
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| (-32602, "tz_transfer_file 缺少 sessionId".to_owned()))?
                    .to_owned();
                let direction = arguments
                    .get("direction")
                    .and_then(Value::as_str)
                    .filter(|value| *value == "upload" || *value == "download")
                    .ok_or_else(|| (-32602, "direction 必须是 upload 或 download".to_owned()))?
                    .to_owned();
                let local_path = arguments
                    .get("localPath")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| (-32602, "tz_transfer_file 缺少 localPath".to_owned()))?
                    .to_owned();
                let remote_path = arguments
                    .get("remotePath")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| (-32602, "tz_transfer_file 缺少 remotePath".to_owned()))?
                    .to_owned();
                let action = FileTransfer {
                    direction,
                    local_path,
                    remote_path,
                    file_id: arguments.get("fileId").and_then(Value::as_str).unwrap_or_default().to_owned(),
                    size: arguments.get("size").and_then(Value::as_u64).unwrap_or(0),
                };
                let request = ActRequest {
                    session_id,
                    idempotency_key: arguments
                        .get("idempotencyKey")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    intent: arguments
                        .get("intent")
                        .and_then(Value::as_str)
                        .unwrap_or("tz_transfer_file")
                        .to_owned(),
                    dry_run: arguments.get("dryRun").and_then(Value::as_bool).unwrap_or(false),
                    action: Some(Action { kind: Some(action::Kind::FileTransfer(action)) }),
                    ..Default::default()
                };
                Ok(self.act_and_record(request, "transfer_file").await)
            }
            "tz_end_session" => {
                let session_id = arguments
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| (-32602, "tz_end_session 缺少 sessionId".to_owned()))?;
                let mut state = self.state.lock().expect("会话状态锁中毒");
                let Some(session) = state.sessions.get_mut(session_id) else {
                    return Ok(tool_error(format!("会话不存在：{session_id}")));
                };
                let already_ended = session.ended_at_ms.is_some();
                if !already_ended {
                    let ended = now_ms();
                    session.ended_at_ms = Some(ended);
                    session.timeline.push(json!({
                        "tsMs": ended,
                        "type": "session_ended"
                    }));
                }
                let ended_at_ms = session.ended_at_ms.unwrap_or_else(now_ms);
                let events = session.timeline.len();
                Ok(tool_success(json!({
                    "sessionId": session_id,
                    "endedAtMs": ended_at_ms,
                    "events": events,
                    "alreadyEnded": already_ended
                })))
            }
            other => Ok(tool_error(format!("未知工具: {other}"))),
        }
    }
}

fn json_value<M: Message>(full_name: &str, message: &M) -> Value {
    message_to_json(full_name, message).unwrap_or_else(|error| json!({ "error": error.to_string() }))
}

fn observation_response(observation: Observation) -> Value {
    json_value("tz.gateway.v1.ObserveResponse", &ObserveResponse { observation: Some(observation) })
}

fn act_response(result: ActResult) -> Value {
    json_value("tz.gateway.v1.ActResponse", &ActResponse { result: Some(result) })
}

fn handoff_response(response: RequestHandoffResponse) -> Value {
    json_value("tz.gateway.v1.RequestHandoffResponse", &response)
}

fn tool_success(payload: Value) -> Value {
    let text = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": payload,
        "isError": false
    })
}

fn tool_error(message: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true
    })
}

/// stdio 传输：逐行读取 JSON-RPC 请求并逐行写回响应。
pub async fn serve_stdio<B: McpBackend + 'static>(server: Arc<McpServer<B>>) -> std::io::Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let stdin = tokio::io::stdin();
    let mut reader = BufReader::new(stdin);
    let mut stdout = tokio::io::stdout();
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line).await?;
        if read == 0 {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(message) => server.handle_message(message).await,
            Err(error) => Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": error.to_string() }
            })),
        };
        if let Some(response) = response {
            let encoded = serde_json::to_string(&response).unwrap_or_else(|_| "{}".into());
            stdout.write_all(encoded.as_bytes()).await?;
            stdout.write_all(b"\n").await?;
            stdout.flush().await?;
        }
    }
    Ok(())
}

/// HTTP 传输：`POST /mcp` 接收 JSON-RPC，通知返回 202。
pub fn http_router<B: McpBackend + 'static>(server: Arc<McpServer<B>>, token: String) -> Router {
    Router::new().route("/mcp", post(http_mcp)).with_state(HttpState { server, token })
}

struct HttpState<B: McpBackend> {
    server: Arc<McpServer<B>>,
    token: String,
}

impl<B: McpBackend> Clone for HttpState<B> {
    fn clone(&self) -> Self {
        Self { server: self.server.clone(), token: self.token.clone() }
    }
}

async fn http_mcp<B: McpBackend + 'static>(
    State(state): State<HttpState<B>>,
    headers: HeaderMap,
    Json(message): Json<Value>,
) -> Response {
    let authorized = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|value| value == state.token);
    if !authorized {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "令牌无效" }))).into_response();
    }
    match state.server.handle_message(message).await {
        Some(response) => Json(response).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tz_types::tz::action::v1::{ActResult, ActStatus};

    struct FakeBackend;

    #[async_trait]
    impl McpBackend for FakeBackend {
        async fn observe(&self, request: ObserveRequest) -> Result<Observation, String> {
            Ok(Observation {
                snapshot_id: format!("snap-{}", request.session_id),
                compact_text: "[window w1 \"测试\" focused]".into(),
                screenshot: vec![0x89, b'P', b'N', b'G'],
                ..Default::default()
            })
        }

        async fn act(&self, request: ActRequest) -> Result<ActResult, String> {
            if request.intent == "fail" {
                return Ok(ActResult {
                    status: ActStatus::Denied as i32,
                    message: "策略拒绝".into(),
                    ..Default::default()
                });
            }
            Ok(ActResult {
                status: ActStatus::Ok as i32,
                message: format!("ok:{}", request.intent),
                audit_record_id: "aud-1".into(),
                ..Default::default()
            })
        }

        async fn request_handoff(
            &self,
            request: RequestHandoffRequest,
        ) -> Result<RequestHandoffResponse, String> {
            Ok(RequestHandoffResponse { accepted: !request.session_id.is_empty() })
        }
    }

    fn server() -> McpServer<FakeBackend> {
        McpServer::new(FakeBackend)
    }

    async fn call(server: &McpServer<FakeBackend>, name: &str, arguments: Value) -> Value {
        server
            .handle_message(json!({
                "jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":name,"arguments":arguments}
            }))
            .await
            .expect("缺少响应")
    }

    async fn start_session(server: &McpServer<FakeBackend>) -> String {
        let response = call(server, "tz_start_session", json!({})).await;
        response["result"]["structuredContent"]["sessionId"]
            .as_str()
            .expect("start session 缺少 sessionId")
            .to_owned()
    }

    fn text_json(response: &Value) -> Value {
        let text = response["result"]["content"][0]["text"].as_str().expect("缺少文本");
        serde_json::from_str(text).expect("文本不是 JSON")
    }

    #[tokio::test]
    async fn initialize_and_tools_list() {
        let server = server();
        let response = server
            .handle_message(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}))
            .await
            .expect("缺少响应");
        assert_eq!(response["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(response["result"]["serverInfo"]["name"], "remoteFuture");
        assert!(response["result"]["capabilities"]["resources"].is_object());
        let response = server
            .handle_message(json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}))
            .await
            .expect("缺少响应");
        let tools = response["result"]["tools"].as_array().expect("tools 不是数组");
        let names: Vec<&str> = tools.iter().filter_map(|tool| tool["name"].as_str()).collect();
        assert_eq!(
            names,
            vec![
                "tz_list_devices",
                "tz_start_session",
                "tz_observe",
                "tz_act",
                "tz_wait_for",
                "tz_request_handoff",
                "tz_transfer_file",
                "tz_end_session"
            ]
        );
        let devices = text_json(&call(&server, "tz_list_devices", json!({})).await);
        assert_eq!(devices["devices"][0]["online"], true);
    }

    #[tokio::test]
    async fn session_lifecycle_timeline_and_screenshot_resources() {
        let server = server();
        let session_id = start_session(&server).await;
        let observe = call(&server, "tz_observe", json!({"sessionId": session_id})).await;
        assert_eq!(observe["result"]["isError"], false);
        let observation = text_json(&observe);
        assert_eq!(observation["observation"]["snapshotId"], format!("snap-{session_id}"));

        let act = call(
            &server,
            "tz_act",
            json!({
                "sessionId": session_id,
                "intent": "点击",
                "action": {"click": {"target": {"point": {"x": 0.5, "y": 0.5}}, "button": "left", "count": 1}}
            }),
        )
        .await;
        let result = text_json(&act);
        assert_eq!(result["result"]["auditRecordId"], "aud-1");

        let timeline_response = server
            .handle_message(json!({
                "jsonrpc":"2.0","id":3,"method":"resources/read",
                "params":{"uri": format!("tz://session/{session_id}/timeline")}
            }))
            .await
            .expect("缺少响应");
        let timeline_text = timeline_response["result"]["contents"][0]["text"].as_str().expect("缺少时间线");
        let timeline: Value = serde_json::from_str(timeline_text).expect("时间线不是 JSON");
        let events = timeline["events"].as_array().expect("events 不是数组");
        assert!(events.iter().any(|event| event["type"] == "session_started"));
        assert!(events.iter().any(|event| event["type"] == "observe"));
        assert!(events.iter().any(|event| event["type"] == "act"));
        assert_eq!(timeline["lastSnapshotId"], format!("snap-{session_id}"));

        let screenshot = server
            .handle_message(json!({
                "jsonrpc":"2.0","id":4,"method":"resources/read",
                "params":{"uri": format!("tz://session/{session_id}/screenshot")}
            }))
            .await
            .expect("缺少响应");
        assert_eq!(screenshot["result"]["contents"][0]["blob"], "iVBORw==");
        let listed = server
            .handle_message(json!({"jsonrpc":"2.0","id":5,"method":"resources/list","params":{}}))
            .await
            .expect("缺少响应");
        assert_eq!(listed["result"]["resources"].as_array().unwrap().len(), 2);
        let templates = server
            .handle_message(json!({"jsonrpc":"2.0","id":6,"method":"resources/templates/list","params":{}}))
            .await
            .expect("缺少响应");
        assert_eq!(templates["result"]["resourceTemplates"].as_array().unwrap().len(), 2);

        let end = call(&server, "tz_end_session", json!({"sessionId": session_id})).await;
        assert_eq!(text_json(&end)["sessionId"], session_id);
        let after_end = call(&server, "tz_observe", json!({"sessionId": session_id})).await;
        assert_eq!(after_end["result"]["isError"], true);
        let timeline_after_end = server
            .handle_message(json!({
                "jsonrpc":"2.0","id":7,"method":"resources/read",
                "params":{"uri": format!("tz://session/{session_id}/timeline")}
            }))
            .await
            .expect("缺少响应");
        let timeline: Value = serde_json::from_str(
            timeline_after_end["result"]["contents"][0]["text"].as_str().expect("缺少时间线"),
        )
        .expect("时间线不是 JSON");
        assert!(timeline["endedAtMs"].as_i64().is_some());
    }

    #[tokio::test]
    async fn wait_transfer_and_handoff_tools_work() {
        let server = server();
        let session_id = start_session(&server).await;
        let wait = call(
            &server,
            "tz_wait_for",
            json!({
                "sessionId": session_id,
                "condition": {"textAppears": {"text": "完成"}},
                "timeoutMs": 1234
            }),
        )
        .await;
        assert_eq!(wait["result"]["isError"], false);
        let wait_result = text_json(&wait);
        assert!(wait_result["result"]["message"].as_str().unwrap_or_default().contains("tz_wait_for"));

        let transfer = call(
            &server,
            "tz_transfer_file",
            json!({
                "sessionId": session_id,
                "direction": "upload",
                "localPath": "/tmp/a.txt",
                "remotePath": "C:/Temp/a.txt",
                "size": 12
            }),
        )
        .await;
        assert_eq!(transfer["result"]["isError"], false);
        let transfer_result = text_json(&transfer);
        assert!(transfer_result["result"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("tz_transfer_file"));

        let handoff = call(
            &server,
            "tz_request_handoff",
            json!({
                "sessionId": session_id,
                "reason": "验证码",
                "message": "请处理"
            }),
        )
        .await;
        assert_eq!(handoff["result"]["isError"], false);
        assert_eq!(text_json(&handoff)["accepted"], true);
    }

    #[tokio::test]
    async fn notifications_and_errors() {
        let server = server();
        assert!(server
            .handle_message(json!({"jsonrpc":"2.0","method":"notifications/initialized","params":{}}))
            .await
            .is_none());
        let response = server
            .handle_message(json!({"jsonrpc":"2.0","id":7,"method":"unknown"}))
            .await
            .expect("缺少响应");
        assert_eq!(response["error"]["code"], -32601);

        let unknown_session = call(&server, "tz_observe", json!({"sessionId": "missing"})).await;
        assert_eq!(unknown_session["result"]["isError"], true);

        let session_id = start_session(&server).await;
        let response = server
            .handle_message(json!({
                "jsonrpc":"2.0","id":8,"method":"tools/call",
                "params":{"name":"tz_act","arguments":{"sessionId": 123}}
            }))
            .await
            .expect("缺少响应");
        assert_eq!(response["error"]["code"], -32602);

        let invalid_wait =
            call(&server, "tz_wait_for", json!({"sessionId": session_id, "condition": "bad"})).await;
        assert_eq!(invalid_wait["error"]["code"], -32602);

        let unknown_tool = call(&server, "observe", json!({"sessionId": session_id})).await;
        assert_eq!(unknown_tool["result"]["isError"], true);
        let unknown_resource = server
            .handle_message(json!({
                "jsonrpc":"2.0","id":9,"method":"resources/read","params":{"uri":"tz://session/missing/timeline"}
            }))
            .await
            .expect("缺少响应");
        assert_eq!(unknown_resource["error"]["code"], -32002);
    }

    #[tokio::test]
    async fn failed_action_is_recorded_and_reported() {
        let server = server();
        let session_id = start_session(&server).await;
        let response = call(
            &server,
            "tz_act",
            json!({
                "sessionId": session_id,
                "intent": "fail",
                "action": {"click": {"target": {"point": {"x": 0.5, "y": 0.5}}}}
            }),
        )
        .await;
        assert_eq!(response["result"]["isError"], false);
        assert_eq!(text_json(&response)["result"]["status"], "ACT_STATUS_DENIED");
        let timeline = server
            .handle_message(json!({
                "jsonrpc":"2.0","id":10,"method":"resources/read",
                "params":{"uri": format!("tz://session/{session_id}/timeline")}
            }))
            .await
            .expect("缺少响应");
        let timeline: Value =
            serde_json::from_str(timeline["result"]["contents"][0]["text"].as_str().expect("缺少时间线"))
                .expect("时间线不是 JSON");
        assert!(timeline["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["type"] == "act" && event["status"] == "ACT_STATUS_DENIED"));
    }

    #[tokio::test]
    async fn http_requires_bearer_and_returns_tool_content() {
        let router = http_router(Arc::new(server()), "mcp-token".into());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
        let addr = listener.local_addr().expect("地址缺失");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        let client = reqwest::Client::new();
        let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}});
        let unauthorized =
            client.post(format!("http://{addr}/mcp")).json(&request).send().await.expect("请求失败");
        assert_eq!(unauthorized.status(), 401);
        let authorized = client
            .post(format!("http://{addr}/mcp"))
            .bearer_auth("mcp-token")
            .json(&request)
            .send()
            .await
            .expect("请求失败");
        assert_eq!(authorized.status(), 200);
        let body: Value = authorized.json().await.expect("解析失败");
        assert_eq!(body["result"]["tools"].as_array().unwrap().len(), 8);
    }
}
