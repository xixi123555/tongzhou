//! LLM Provider 抽象：OpenAI 兼容（OpenAI / vLLM / Ollama）、Anthropic Messages，
//! 提供非流式与流式文本输出、工具定义与工具调用解析，供参考 Agent 与云端编排使用。

use async_trait::async_trait;
use futures_util::Stream;
use futures_util::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::pin::Pin;
use std::time::Duration;
use tokio_stream::wrappers::ReceiverStream;

/// 对话角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

/// 模型发起的工具调用。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// 提供给模型的工具定义（JSON Schema）。
#[derive(Debug, Clone)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// 图片附件（base64 编码；用于视觉理解输入）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageAttachment {
    /// MIME 类型，例如 image/png、image/jpeg。
    pub mime_type: String,
    /// 图片内容的 base64 文本（不含 data: 前缀）。
    pub data_base64: String,
}

/// 一条对话消息。
#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub tool_call_id: Option<String>,
    pub name: Option<String>,
    pub images: Vec<ImageAttachment>,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: Role::System,
            content: content.into(),
            tool_calls: vec![],
            tool_call_id: None,
            name: None,
            images: vec![],
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            content: content.into(),
            tool_calls: vec![],
            tool_call_id: None,
            name: None,
            images: vec![],
        }
    }

    /// 带图片的用户消息（例如界面截图 + 文字指令）。
    pub fn user_with_images(content: impl Into<String>, images: Vec<ImageAttachment>) -> Self {
        Self {
            role: Role::User,
            content: content.into(),
            tool_calls: vec![],
            tool_call_id: None,
            name: None,
            images,
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: Role::Assistant,
            content: content.into(),
            tool_calls: vec![],
            tool_call_id: None,
            name: None,
            images: vec![],
        }
    }

    pub fn tool_result(
        tool_call_id: impl Into<String>,
        name: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            role: Role::Tool,
            content: content.into(),
            tool_calls: vec![],
            tool_call_id: Some(tool_call_id.into()),
            name: Some(name.into()),
            images: vec![],
        }
    }
}

/// 一次补全请求。
#[derive(Debug, Clone, Default)]
pub struct LlmRequest {
    pub model: Option<String>,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolDefinition>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
}

/// 非流式补全结果。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LlmResponse {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: String,
}

/// 流式增量。
#[derive(Debug, Clone, PartialEq)]
pub enum LlmDelta {
    Text(String),
    Done,
}

/// 流式输出。
pub type LlmStream = Pin<Box<dyn Stream<Item = Result<LlmDelta, LlmError>> + Send>>;

/// Provider 错误。
#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("配置错误: {0}")]
    Config(String),
    #[error("HTTP 请求失败: {0}")]
    Http(#[from] reqwest::Error),
    #[error("模型服务返回错误（HTTP {status}）: {body}")]
    Status { status: u16, body: String },
    #[error("响应解析失败: {0}")]
    Parse(String),
}

/// LLM Provider。
#[async_trait]
pub trait LlmProvider: Send + Sync {
    fn name(&self) -> &str;
    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError>;

    /// 默认流式实现：调用非流式补全并按块发出。
    async fn stream(&self, request: &LlmRequest) -> Result<LlmStream, LlmError> {
        let response = self.complete(request).await?;
        let deltas = vec![Ok(LlmDelta::Text(response.content)), Ok(LlmDelta::Done)];
        Ok(Box::pin(futures_util::stream::iter(deltas)))
    }
}

fn build_client() -> Result<Client, LlmError> {
    Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|error| LlmError::Config(error.to_string()))
}

/// OpenAI 兼容 Provider（OpenAI、vLLM、Ollama 的 /v1 端点等）。
pub struct OpenAiProvider {
    name: String,
    base_url: String,
    api_key: Option<String>,
    model: String,
    client: Client,
}

impl OpenAiProvider {
    pub fn new(
        base_url: impl Into<String>,
        api_key: Option<String>,
        model: impl Into<String>,
    ) -> Result<Self, LlmError> {
        Ok(Self {
            name: "openai-compatible".into(),
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            api_key,
            model: model.into(),
            client: build_client()?,
        })
    }

    /// 本地 Ollama（OpenAI 兼容端点）。
    pub fn ollama(model: impl Into<String>) -> Result<Self, LlmError> {
        let mut provider = Self::new("http://127.0.0.1:11434/v1", None, model)?;
        provider.name = "ollama".into();
        Ok(provider)
    }

    fn endpoint(&self) -> String {
        format!("{}/chat/completions", self.base_url)
    }

    fn build_body(&self, request: &LlmRequest, stream: bool) -> Value {
        let messages: Vec<Value> = request
            .messages
            .iter()
            .map(|message| {
                let role = match message.role {
                    Role::System => "system",
                    Role::User => "user",
                    Role::Assistant => "assistant",
                    Role::Tool => "tool",
                };
                let content = if message.role == Role::User && !message.images.is_empty() {
                    let mut parts = vec![json!({ "type": "text", "text": message.content })];
                    for image in &message.images {
                        parts.push(json!({
                            "type": "image_url",
                            "image_url": { "url": format!("data:{};base64,{}", image.mime_type, image.data_base64) }
                        }));
                    }
                    Value::Array(parts)
                } else {
                    json!(message.content)
                };
                let mut value = json!({ "role": role, "content": content });
                if !message.tool_calls.is_empty() {
                    value["tool_calls"] = Value::Array(
                        message
                            .tool_calls
                            .iter()
                            .map(|call| {
                                json!({
                                    "id": call.id,
                                    "type": "function",
                                    "function": {
                                        "name": call.name,
                                        "arguments": call.arguments.to_string()
                                    }
                                })
                            })
                            .collect(),
                    );
                }
                if let Some(tool_call_id) = &message.tool_call_id {
                    value["tool_call_id"] = json!(tool_call_id);
                }
                if let Some(name) = &message.name {
                    value["name"] = json!(name);
                }
                value
            })
            .collect();
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.parameters
                    }
                })
            })
            .collect();
        let mut body = json!({
            "model": request.model.clone().unwrap_or_else(|| self.model.clone()),
            "messages": messages,
            "stream": stream
        });
        if !tools.is_empty() {
            body["tools"] = Value::Array(tools);
        }
        if let Some(max_tokens) = request.max_tokens {
            body["max_tokens"] = json!(max_tokens);
        }
        if let Some(temperature) = request.temperature {
            body["temperature"] = json!(temperature);
        }
        body
    }

    fn request_builder(&self, body: &Value) -> reqwest::RequestBuilder {
        let mut builder = self.client.post(self.endpoint()).json(body);
        if let Some(key) = &self.api_key {
            builder = builder.bearer_auth(key);
        }
        builder
    }
}

fn parse_tool_arguments(raw: &Value) -> Value {
    match raw {
        Value::String(text) => serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.clone())),
        other => other.clone(),
    }
}

#[async_trait]
impl LlmProvider for OpenAiProvider {
    fn name(&self) -> &str {
        &self.name
    }

    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        let body = self.build_body(request, false);
        let response = self.request_builder(&body).send().await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(LlmError::Status { status: status.as_u16(), body });
        }
        let value: Value = response.json().await?;
        let message = value
            .pointer("/choices/0/message")
            .ok_or_else(|| LlmError::Parse("缺少 choices[0].message".into()))?;
        let content = message.get("content").and_then(Value::as_str).unwrap_or_default().to_owned();
        let tool_calls = message
            .get("tool_calls")
            .and_then(Value::as_array)
            .map(|calls| {
                calls
                    .iter()
                    .filter_map(|call| {
                        let id = call.get("id")?.as_str()?.to_owned();
                        let function = call.get("function")?;
                        let name = function.get("name")?.as_str()?.to_owned();
                        let arguments =
                            function.get("arguments").map(parse_tool_arguments).unwrap_or_else(|| json!({}));
                        Some(ToolCall { id, name, arguments })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let finish_reason =
            value.pointer("/choices/0/finish_reason").and_then(Value::as_str).unwrap_or("stop").to_owned();
        Ok(LlmResponse { content, tool_calls, finish_reason })
    }

    async fn stream(&self, request: &LlmRequest) -> Result<LlmStream, LlmError> {
        let body = self.build_body(request, true);
        let response = self.request_builder(&body).send().await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(LlmError::Status { status: status.as_u16(), body });
        }
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<LlmDelta, LlmError>>(32);
        tokio::spawn(async move {
            let mut bytes_stream = response.bytes_stream();
            let mut buffer = String::new();
            while let Some(chunk) = bytes_stream.next().await {
                match chunk {
                    Ok(bytes) => {
                        buffer.push_str(&String::from_utf8_lossy(&bytes));
                        while let Some(position) = buffer.find('\n') {
                            let line = buffer[..position].trim().to_owned();
                            buffer.drain(..=position);
                            let Some(data) = line.strip_prefix("data:") else {
                                continue;
                            };
                            let data = data.trim();
                            if data == "[DONE]" {
                                let _ = tx.send(Ok(LlmDelta::Done)).await;
                                return;
                            }
                            if let Ok(value) = serde_json::from_str::<Value>(data) {
                                if let Some(text) =
                                    value.pointer("/choices/0/delta/content").and_then(Value::as_str)
                                {
                                    if !text.is_empty()
                                        && tx.send(Ok(LlmDelta::Text(text.to_owned()))).await.is_err()
                                    {
                                        return;
                                    }
                                }
                            }
                        }
                    }
                    Err(error) => {
                        let _ = tx.send(Err(LlmError::Http(error))).await;
                        return;
                    }
                }
            }
            let _ = tx.send(Ok(LlmDelta::Done)).await;
        });
        Ok(Box::pin(ReceiverStream::new(rx)))
    }
}

/// Anthropic Messages Provider。
pub struct AnthropicProvider {
    base_url: String,
    api_key: String,
    model: String,
    client: Client,
}

impl AnthropicProvider {
    pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> Result<Self, LlmError> {
        Self::with_base_url("https://api.anthropic.com", api_key, model)
    }

    pub fn with_base_url(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        model: impl Into<String>,
    ) -> Result<Self, LlmError> {
        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            api_key: api_key.into(),
            model: model.into(),
            client: build_client()?,
        })
    }

    fn build_body(&self, request: &LlmRequest, stream: bool) -> Value {
        let mut system = String::new();
        let mut messages: Vec<Value> = Vec::new();
        for message in &request.messages {
            match message.role {
                Role::System => {
                    if !system.is_empty() {
                        system.push('\n');
                    }
                    system.push_str(&message.content);
                }
                Role::User => {
                    if message.images.is_empty() {
                        messages.push(json!({ "role": "user", "content": message.content }));
                    } else {
                        let mut blocks = Vec::new();
                        if !message.content.is_empty() {
                            blocks.push(json!({ "type": "text", "text": message.content }));
                        }
                        for image in &message.images {
                            blocks.push(json!({
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": image.mime_type,
                                    "data": image.data_base64
                                }
                            }));
                        }
                        messages.push(json!({ "role": "user", "content": blocks }));
                    }
                }
                Role::Assistant => {
                    let mut blocks = Vec::new();
                    if !message.content.is_empty() {
                        blocks.push(json!({ "type": "text", "text": message.content }));
                    }
                    for call in &message.tool_calls {
                        blocks.push(json!({
                            "type": "tool_use",
                            "id": call.id,
                            "name": call.name,
                            "input": call.arguments
                        }));
                    }
                    messages.push(json!({ "role": "assistant", "content": blocks }));
                }
                Role::Tool => messages.push(json!({
                    "role": "user",
                    "content": [{
                        "type": "tool_result",
                        "tool_use_id": message.tool_call_id.clone().unwrap_or_default(),
                        "content": message.content
                    }]
                })),
            }
        }
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "input_schema": tool.parameters
                })
            })
            .collect();
        let mut body = json!({
            "model": request.model.clone().unwrap_or_else(|| self.model.clone()),
            "max_tokens": request.max_tokens.unwrap_or(4096),
            "messages": messages,
            "stream": stream
        });
        if !system.is_empty() {
            body["system"] = json!(system);
        }
        if !tools.is_empty() {
            body["tools"] = Value::Array(tools);
        }
        if let Some(temperature) = request.temperature {
            body["temperature"] = json!(temperature);
        }
        body
    }
}

#[async_trait]
impl LlmProvider for AnthropicProvider {
    fn name(&self) -> &str {
        "anthropic"
    }

    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        let body = self.build_body(request, false);
        let response = self
            .client
            .post(format!("{}/v1/messages", self.base_url))
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(LlmError::Status { status: status.as_u16(), body });
        }
        let value: Value = response.json().await?;
        let mut content = String::new();
        let mut tool_calls = Vec::new();
        if let Some(blocks) = value.get("content").and_then(Value::as_array) {
            for block in blocks {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(text) = block.get("text").and_then(Value::as_str) {
                            content.push_str(text);
                        }
                    }
                    Some("tool_use") => {
                        let Some(id) = block.get("id").and_then(Value::as_str) else { continue };
                        let Some(name) = block.get("name").and_then(Value::as_str) else { continue };
                        let arguments = block.get("input").cloned().unwrap_or_else(|| json!({}));
                        tool_calls.push(ToolCall { id: id.to_owned(), name: name.to_owned(), arguments });
                    }
                    _ => {}
                }
            }
        }
        let finish_reason = value.get("stop_reason").and_then(Value::as_str).unwrap_or("stop").to_owned();
        Ok(LlmResponse { content, tool_calls, finish_reason })
    }

    async fn stream(&self, request: &LlmRequest) -> Result<LlmStream, LlmError> {
        let body = self.build_body(request, true);
        let response = self
            .client
            .post(format!("{}/v1/messages", self.base_url))
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(LlmError::Status { status: status.as_u16(), body });
        }
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<LlmDelta, LlmError>>(32);
        tokio::spawn(async move {
            let mut bytes_stream = response.bytes_stream();
            let mut buffer = String::new();
            while let Some(chunk) = bytes_stream.next().await {
                match chunk {
                    Ok(bytes) => {
                        buffer.push_str(&String::from_utf8_lossy(&bytes));
                        while let Some(position) = buffer.find('\n') {
                            let line = buffer[..position].trim().to_owned();
                            buffer.drain(..=position);
                            let Some(data) = line.strip_prefix("data:") else { continue };
                            let data = data.trim();
                            if data.is_empty() {
                                continue;
                            }
                            if let Ok(value) = serde_json::from_str::<Value>(data) {
                                match value.get("type").and_then(Value::as_str) {
                                    Some("content_block_delta") => {
                                        if value.pointer("/delta/type").and_then(Value::as_str)
                                            == Some("text_delta")
                                        {
                                            if let Some(text) =
                                                value.pointer("/delta/text").and_then(Value::as_str)
                                            {
                                                if !text.is_empty()
                                                    && tx
                                                        .send(Ok(LlmDelta::Text(text.to_owned())))
                                                        .await
                                                        .is_err()
                                                {
                                                    return;
                                                }
                                            }
                                        }
                                    }
                                    Some("message_stop") => {
                                        let _ = tx.send(Ok(LlmDelta::Done)).await;
                                        return;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    Err(error) => {
                        let _ = tx.send(Err(LlmError::Http(error))).await;
                        return;
                    }
                }
            }
            let _ = tx.send(Ok(LlmDelta::Done)).await;
        });
        Ok(Box::pin(ReceiverStream::new(rx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::State;
    use axum::routing::post;
    use axum::{Json, Router};
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex};

    async fn spawn_server(router: Router) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
        let addr = listener.local_addr().expect("地址缺失");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        addr
    }

    fn sample_request() -> LlmRequest {
        LlmRequest {
            model: Some("test-model".into()),
            messages: vec![ChatMessage::system("你是助手"), ChatMessage::user("点击确定")],
            tools: vec![ToolDefinition {
                name: "act".into(),
                description: "执行动作".into(),
                parameters: json!({"type":"object","properties":{"kind":{"type":"string"}}}),
            }],
            max_tokens: Some(256),
            temperature: Some(0.2),
        }
    }

    #[tokio::test]
    async fn openai_compatible_complete_and_stream() {
        let captured: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let state = captured.clone();
        let router = Router::new()
            .route(
                "/v1/chat/completions",
                post(|State(state): State<Arc<Mutex<Vec<Value>>>>, Json(body): Json<Value>| async move {
                    let stream = body.get("stream").and_then(Value::as_bool).unwrap_or(false);
                    state.lock().unwrap().push(body);
                    if stream {
                        let sse = concat!(
                            "data: {\"choices\":[{\"delta\":{\"content\":\"你\"}}]}\n\n",
                            "data: {\"choices\":[{\"delta\":{\"content\":\"好\"}}]}\n\n",
                            "data: [DONE]\n\n"
                        );
                        axum::response::Response::builder()
                            .header("content-type", "text/event-stream")
                            .body(axum::body::Body::from(sse))
                            .unwrap()
                    } else {
                        axum::response::Response::builder()
                        .header("content-type", "application/json")
                        .body(axum::body::Body::from(
                            json!({
                                "choices": [{
                                    "message": {
                                        "content": "先观测界面",
                                        "tool_calls": [{
                                            "id": "call-1",
                                            "type": "function",
                                            "function": {"name": "act", "arguments": "{\"kind\":\"observe\"}"}
                                        }]
                                    },
                                    "finish_reason": "tool_calls"
                                }]
                            })
                            .to_string(),
                        ))
                        .unwrap()
                    }
                }),
            )
            .with_state(state);
        let addr = spawn_server(router).await;
        let provider = OpenAiProvider::new(format!("http://{addr}/v1"), Some("sk-test".into()), "test-model")
            .expect("创建 Provider 失败");
        let response = provider.complete(&sample_request()).await.expect("补全失败");
        assert_eq!(response.content, "先观测界面");
        assert_eq!(response.finish_reason, "tool_calls");
        assert_eq!(response.tool_calls[0].name, "act");
        assert_eq!(response.tool_calls[0].arguments["kind"], "observe");
        {
            let requests = captured.lock().unwrap();
            let request = requests.last().unwrap();
            assert_eq!(request["model"], "test-model");
            assert_eq!(request["messages"][0]["role"], "system");
            assert_eq!(request["tools"][0]["function"]["name"], "act");
            assert_eq!(request["max_tokens"], 256);
        }

        let mut stream = provider.stream(&sample_request()).await.expect("流式失败");
        let mut text = String::new();
        let mut saw_done = false;
        while let Some(delta) = stream.next().await {
            match delta.expect("流式增量失败") {
                LlmDelta::Text(chunk) => text.push_str(&chunk),
                LlmDelta::Done => saw_done = true,
            }
        }
        assert_eq!(text, "你好");
        assert!(saw_done);
        assert_eq!(captured.lock().unwrap().last().unwrap()["stream"], true);
    }

    #[tokio::test]
    async fn anthropic_complete_parses_text_and_tool_use() {
        let captured: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let state = captured.clone();
        let router = Router::new()
            .route(
                "/v1/messages",
                post(|State(state): State<Arc<Mutex<Vec<Value>>>>, Json(body): Json<Value>| async move {
                    state.lock().unwrap().push(body);
                    Json(json!({
                        "content": [
                            {"type": "text", "text": "好的"},
                            {"type": "tool_use", "id": "toolu_1", "name": "act", "input": {"kind": "click"}}
                        ],
                        "stop_reason": "tool_use"
                    }))
                }),
            )
            .with_state(state);
        let addr = spawn_server(router).await;
        let provider = AnthropicProvider::with_base_url(format!("http://{addr}"), "sk-ant", "claude-test")
            .expect("创建 Provider 失败");
        let mut request = sample_request();
        request.model = None;
        let response = provider.complete(&request).await.expect("补全失败");
        assert_eq!(response.content, "好的");
        assert_eq!(response.tool_calls[0].id, "toolu_1");
        assert_eq!(response.tool_calls[0].arguments["kind"], "click");
        let requests = captured.lock().unwrap();
        let body = requests.last().unwrap();
        assert_eq!(body["model"], "claude-test");
        assert_eq!(body["system"], "你是助手");
        assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
    }

    #[tokio::test]
    async fn http_errors_are_reported_with_status_and_body() {
        let router = Router::new().route(
            "/v1/chat/completions",
            post(|| async { (axum::http::StatusCode::UNAUTHORIZED, "invalid key") }),
        );
        let addr = spawn_server(router).await;
        let provider = OpenAiProvider::new(format!("http://{addr}/v1"), None, "m").expect("创建失败");
        let error = provider.complete(&sample_request()).await.expect_err("应失败");
        match error {
            LlmError::Status { status, body } => {
                assert_eq!(status, 401);
                assert!(body.contains("invalid key"));
            }
            other => panic!("期望 Status 错误，收到 {other:?}"),
        }
    }

    #[tokio::test]
    async fn image_inputs_are_encoded_for_openai_and_anthropic() {
        type Captured = Arc<Mutex<Vec<(String, Value)>>>;
        let captured: Captured = Arc::new(Mutex::new(Vec::new()));
        let state = captured.clone();
        let router = Router::new()
            .route(
                "/v1/chat/completions",
                post(|State(state): State<Captured>, Json(body): Json<Value>| async move {
                    state.lock().unwrap().push(("openai".into(), body));
                    Json(json!({"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}]}))
                }),
            )
            .route(
                "/v1/messages",
                post(|State(state): State<Captured>, Json(body): Json<Value>| async move {
                    state.lock().unwrap().push(("anthropic".into(), body));
                    Json(json!({"content":[{"type":"text","text":"ok"}],"stop_reason":"stop"}))
                }),
            )
            .with_state(state);
        let addr = spawn_server(router).await;
        let image = ImageAttachment { mime_type: "image/png".into(), data_base64: "iVBORw==".into() };
        let request = LlmRequest {
            model: Some("vision-model".into()),
            messages: vec![ChatMessage::user_with_images("看图点击", vec![image])],
            ..Default::default()
        };
        let openai =
            OpenAiProvider::new(format!("http://{addr}/v1"), None, "vision-model").expect("创建失败");
        openai.complete(&request).await.expect("OpenAI 补全失败");
        let anthropic = AnthropicProvider::with_base_url(format!("http://{addr}"), "sk-ant", "vision-model")
            .expect("创建失败");
        anthropic.complete(&request).await.expect("Anthropic 补全失败");

        let requests = captured.lock().unwrap();
        let openai_body = &requests.iter().find(|(name, _)| name == "openai").expect("缺少 OpenAI 请求").1;
        assert_eq!(openai_body["messages"][0]["content"][1]["type"], "image_url");
        assert_eq!(
            openai_body["messages"][0]["content"][1]["image_url"]["url"],
            "data:image/png;base64,iVBORw=="
        );
        let anthropic_body =
            &requests.iter().find(|(name, _)| name == "anthropic").expect("缺少 Anthropic 请求").1;
        assert_eq!(anthropic_body["messages"][0]["content"][1]["type"], "image");
        assert_eq!(anthropic_body["messages"][0]["content"][1]["source"]["media_type"], "image/png");
        assert_eq!(anthropic_body["messages"][0]["content"][1]["source"]["data"], "iVBORw==");
    }

    #[tokio::test]
    async fn anthropic_stream_parses_text_deltas() {
        let captured: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let state = captured.clone();
        let router = Router::new()
            .route(
                "/v1/messages",
                post(|State(state): State<Arc<Mutex<Vec<Value>>>>, Json(body): Json<Value>| async move {
                    state.lock().unwrap().push(body);
                    let sse = concat!(
                        "event: message_start\ndata: {\"type\":\"message_start\"}\n\n",
                        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"你\"}}\n\n",
                        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"好\"}}\n\n",
                        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
                    );
                    axum::response::Response::builder()
                        .header("content-type", "text/event-stream")
                        .body(axum::body::Body::from(sse))
                        .unwrap()
                }),
            )
            .with_state(state);
        let addr = spawn_server(router).await;
        let provider = AnthropicProvider::with_base_url(format!("http://{addr}"), "sk-ant", "claude-test")
            .expect("创建失败");
        let mut stream = provider.stream(&sample_request()).await.expect("流式失败");
        let mut text = String::new();
        let mut saw_done = false;
        while let Some(delta) = stream.next().await {
            match delta.expect("增量失败") {
                LlmDelta::Text(chunk) => text.push_str(&chunk),
                LlmDelta::Done => saw_done = true,
            }
        }
        assert_eq!(text, "你好");
        assert!(saw_done);
        assert_eq!(captured.lock().unwrap().last().unwrap()["stream"], true);
    }

    #[test]
    fn ollama_provider_uses_local_endpoint() {
        let provider = OpenAiProvider::ollama("qwen2.5").expect("创建失败");
        assert_eq!(provider.name(), "ollama");
        assert_eq!(provider.endpoint(), "http://127.0.0.1:11434/v1/chat/completions");
    }
}
