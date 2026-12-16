//! MCP Server（stdio + HTTP JSON-RPC）：把网关 ActionService 暴露为 MCP 工具。
//!
//! 工具：`observe`、`act`、`act_batch`、`handoff`。协议消息为 JSON-RPC 2.0；
//! 工具参数与结果中的业务对象统一使用 proto JSON（由 `tz_types::protojson` 转换），
//! 后端通过 [`McpBackend`] 抽象，生产实现走 [`GatewayHttpBackend`] 调用 REST 网关。

use async_trait::async_trait;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use prost::Message;
use serde_json::{json, Value};
use std::sync::Arc;
use tz_types::protojson::{json_to_message, message_to_json};
use tz_types::tz::action::v1::{ActRequest, ActResult, Observation, ObserveRequest};
use tz_types::tz::gateway::v1::{
    ActBatchRequest, ActBatchResponse, ActResponse, ObserveResponse, RequestHandoffRequest,
    RequestHandoffResponse,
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

/// MCP Server。
pub struct McpServer<B: McpBackend> {
    backend: B,
}

impl<B: McpBackend> McpServer<B> {
    pub fn new(backend: B) -> Self {
        Self { backend }
    }

    /// 工具列表（tools/list 响应中的 tools）。
    pub fn tool_definitions() -> Vec<Value> {
        vec![
            json!({
                "name": "observe",
                "description": "观测当前被控端界面，返回 Observation（含 snapshot_id、elements、compact_text）；元素 ref 仅在本次 snapshot_id 内有效。",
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
                "name": "act",
                "description": "执行一个动作（tz.action.v1.ActRequest 的 proto JSON）。必须先 observe，并用最新 snapshot_id 引用元素。",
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
                "name": "act_batch",
                "description": "批量按顺序执行动作。",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "requests": { "type": "array", "items": { "type": "object" } },
                        "stopOnError": { "type": "boolean" }
                    },
                    "required": ["requests"]
                }
            }),
            json!({
                "name": "handoff",
                "description": "请求人工接管当前会话（验证码、需要用户决策、登录等）。",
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
        ]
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
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "remoteFuture", "version": env!("CARGO_PKG_VERSION") }
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": Self::tool_definitions() })),
            "tools/call" => self.call_tool(params).await,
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

    async fn call_tool(&self, params: Value) -> Result<Value, (i32, String)> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| (-32602, "tools/call 缺少 name".to_owned()))?;
        let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
        match name {
            "observe" => {
                let request: ObserveRequest = json_to_message("tz.action.v1.ObserveRequest", arguments)
                    .map_err(|error| (-32602, error.to_string()))?;
                match self.backend.observe(request).await {
                    Ok(observation) => Ok(tool_success(observation_response(observation))),
                    Err(error) => Ok(tool_error(error)),
                }
            }
            "act" => {
                let request: ActRequest = json_to_message("tz.action.v1.ActRequest", arguments)
                    .map_err(|error| (-32602, error.to_string()))?;
                match self.backend.act(request).await {
                    Ok(result) => Ok(tool_success(act_response(result))),
                    Err(error) => Ok(tool_error(error)),
                }
            }
            "act_batch" => {
                let request: ActBatchRequest = json_to_message("tz.gateway.v1.ActBatchRequest", arguments)
                    .map_err(|error| (-32602, error.to_string()))?;
                let mut results = Vec::with_capacity(request.requests.len());
                for act_request in request.requests {
                    match self.backend.act(act_request).await {
                        Ok(result) => {
                            let failed = result.status != tz_types::tz::action::v1::ActStatus::Ok as i32;
                            results.push(result);
                            if failed && request.stop_on_error {
                                break;
                            }
                        }
                        Err(error) => return Ok(tool_error(error)),
                    }
                }
                let value = act_batch_response(results);
                Ok(tool_success(value))
            }
            "handoff" => {
                let request: RequestHandoffRequest =
                    json_to_message("tz.gateway.v1.RequestHandoffRequest", arguments)
                        .map_err(|error| (-32602, error.to_string()))?;
                match self.backend.request_handoff(request).await {
                    Ok(response) => Ok(tool_success(handoff_response(response))),
                    Err(error) => Ok(tool_error(error)),
                }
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

fn act_batch_response(results: Vec<ActResult>) -> Value {
    json_value("tz.gateway.v1.ActBatchResponse", &ActBatchResponse { results })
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

    #[tokio::test]
    async fn initialize_and_tools_list() {
        let server = server();
        let response = server
            .handle_message(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}))
            .await
            .expect("缺少响应");
        assert_eq!(response["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(response["result"]["serverInfo"]["name"], "remoteFuture");
        let response = server
            .handle_message(json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}))
            .await
            .expect("缺少响应");
        let tools = response["result"]["tools"].as_array().expect("tools 不是数组");
        let names: Vec<&str> = tools.iter().filter_map(|tool| tool["name"].as_str()).collect();
        assert_eq!(names, vec!["observe", "act", "act_batch", "handoff"]);
    }

    #[tokio::test]
    async fn call_observe_act_batch_and_handoff() {
        let server = server();
        let response = server
            .handle_message(json!({
                "jsonrpc":"2.0","id":3,"method":"tools/call",
                "params":{"name":"observe","arguments":{"sessionId":"s-1"}}
            }))
            .await
            .expect("缺少响应");
        let text = response["result"]["content"][0]["text"].as_str().expect("缺少文本");
        let parsed: Value = serde_json::from_str(text).expect("文本不是 JSON");
        assert_eq!(parsed["observation"]["snapshotId"], "snap-s-1");
        assert_eq!(response["result"]["isError"], false);

        let response = server
            .handle_message(json!({
                "jsonrpc":"2.0","id":4,"method":"tools/call",
                "params":{"name":"act","arguments":{
                    "sessionId":"s-1","intent":"点击",
                    "action":{"click":{"target":{"point":{"x":0.5,"y":0.5}},"button":"left","count":1}}
                }}
            }))
            .await
            .expect("缺少响应");
        let text = response["result"]["content"][0]["text"].as_str().expect("缺少文本");
        let parsed: Value = serde_json::from_str(text).expect("文本不是 JSON");
        assert_eq!(parsed["result"]["auditRecordId"], "aud-1");

        let response = server
            .handle_message(json!({
                "jsonrpc":"2.0","id":5,"method":"tools/call",
                "params":{"name":"act_batch","arguments":{"requests":[
                    {"sessionId":"s-1","intent":"a","action":{"click":{"target":{"point":{"x":0.5,"y":0.5}}}}},
                    {"sessionId":"s-1","intent":"fail","action":{"click":{"target":{"point":{"x":0.5,"y":0.5}}}}},
                    {"sessionId":"s-1","intent":"c","action":{"click":{"target":{"point":{"x":0.5,"y":0.5}}}}}
                ],"stopOnError":true}}
            }))
            .await
            .expect("缺少响应");
        let text = response["result"]["content"][0]["text"].as_str().expect("缺少文本");
        let parsed: Value = serde_json::from_str(text).expect("文本不是 JSON");
        assert_eq!(parsed["results"].as_array().unwrap().len(), 2);

        let response = server
            .handle_message(json!({
                "jsonrpc":"2.0","id":6,"method":"tools/call",
                "params":{"name":"handoff","arguments":{"sessionId":"s-1","reason":"验证码","message":"请处理"}}
            }))
            .await
            .expect("缺少响应");
        let text = response["result"]["content"][0]["text"].as_str().expect("缺少文本");
        let parsed: Value = serde_json::from_str(text).expect("文本不是 JSON");
        assert_eq!(parsed["accepted"], true);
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
        let response = server
            .handle_message(json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"act","arguments":{"sessionId":123}}}))
            .await
            .expect("缺少响应");
        assert_eq!(response["error"]["code"], -32602);
        let response = server
            .handle_message(json!({
                "jsonrpc":"2.0","id":9,"method":"tools/call",
                "params":{"name":"act","arguments":{"sessionId":"s-1","intent":"fail","action":{"click":{"target":{"point":{"x":0.5,"y":0.5}}}}}}
            }))
            .await
            .expect("缺少响应");
        assert_eq!(response["result"]["isError"], false);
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
        assert_eq!(body["result"]["tools"].as_array().unwrap().len(), 4);
    }
}
