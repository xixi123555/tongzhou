//! 算力网关（P9-3）：把被控端本机的 Ollama/vLLM 等 OpenAI 兼容服务暴露给同一账号的
//! 其他设备。仅接受所有者设备的 Bearer 令牌；当前为 HTTP 代理核心，物理隧道/设备注册
//! 与 TLS 由 TZ 传输层（P1-3）或后续部署接入。

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use bytes::Bytes;
use futures_util::StreamExt;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// 设备访问凭证：令牌 →（用户 ID、设备 ID）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCredential {
    pub token: String,
    pub user_id: String,
    pub device_id: String,
}

/// 算力网关配置。
#[derive(Debug, Clone)]
pub struct ComputeGatewayConfig {
    /// 本地模型所属用户；只允许该用户的设备调用。
    pub owner_user_id: String,
    /// 被允许的设备令牌列表。
    pub devices: Vec<DeviceCredential>,
    /// 上游 OpenAI 兼容服务基地址（Ollama/vLLM，如 http://127.0.0.1:11434）。
    pub upstream_base_url: String,
    /// 上游鉴权密钥（可选；Ollama 通常不需要）。
    pub upstream_api_key: Option<String>,
    pub upstream_timeout: Duration,
}

impl ComputeGatewayConfig {
    pub fn new(
        owner_user_id: impl Into<String>,
        upstream_base_url: impl Into<String>,
        devices: Vec<DeviceCredential>,
    ) -> Self {
        Self {
            owner_user_id: owner_user_id.into(),
            devices,
            upstream_base_url: upstream_base_url.into().trim_end_matches('/').to_owned(),
            upstream_api_key: None,
            upstream_timeout: Duration::from_secs(120),
        }
    }
}

/// 网关初始化错误。
#[derive(Debug, thiserror::Error)]
pub enum ComputeGatewayError {
    #[error("构建设备令牌表失败: {0}")]
    DuplicateToken(String),
    #[error("HTTP 客户端创建失败: {0}")]
    Client(#[from] reqwest::Error),
}

/// 算力网关。
pub struct ComputeGateway {
    config: ComputeGatewayConfig,
    devices: HashMap<String, DeviceCredential>,
    client: reqwest::Client,
}

impl ComputeGateway {
    pub fn new(config: ComputeGatewayConfig) -> Result<Self, ComputeGatewayError> {
        let mut devices = HashMap::new();
        for device in &config.devices {
            if devices.insert(device.token.clone(), device.clone()).is_some() {
                return Err(ComputeGatewayError::DuplicateToken(device.token.clone()));
            }
        }
        let client = reqwest::Client::builder().timeout(config.upstream_timeout).build()?;
        Ok(Self { config, devices, client })
    }

    pub fn router(self: Arc<Self>) -> Router {
        Router::new().route("/healthz", get(healthz)).route("/v1/{*path}", any(proxy)).with_state(self)
    }

    fn authorize(
        &self,
        headers: &HeaderMap,
    ) -> Result<&DeviceCredential, (StatusCode, Json<serde_json::Value>)> {
        let token = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .ok_or_else(|| (StatusCode::UNAUTHORIZED, Json(json!({"error": "缺少设备令牌"}))))?;
        let device = self
            .devices
            .get(token)
            .ok_or_else(|| (StatusCode::UNAUTHORIZED, Json(json!({"error": "设备令牌无效"}))))?;
        if device.user_id != self.config.owner_user_id {
            return Err((StatusCode::FORBIDDEN, Json(json!({"error": "仅所有者本人的设备可访问"}))));
        }
        Ok(device)
    }

    /// 转发 `/v1/{path}` 到上游并透传响应（支持 SSE 流式）。
    async fn forward(&self, method: Method, path: &str, headers: &HeaderMap, body: Bytes) -> Response {
        let url = format!("{}/v1/{}", self.config.upstream_base_url, path);
        let mut request = self.client.request(method, &url);
        for name in [header::CONTENT_TYPE, header::ACCEPT] {
            if let Some(value) = headers.get(&name) {
                request = request.header(name, value);
            }
        }
        if let Some(key) = &self.config.upstream_api_key {
            request = request.bearer_auth(key);
        }
        let response = match request.body(body).send().await {
            Ok(response) => response,
            Err(error) => {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({"error": format!("上游模型服务请求失败: {error}")})),
                )
                    .into_response();
            }
        };
        let status = StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let mut builder = Response::builder().status(status);
        for name in [header::CONTENT_TYPE, header::CACHE_CONTROL] {
            if let Some(value) = response.headers().get(&name) {
                builder = builder.header(name, value);
            }
        }
        let stream = response.bytes_stream().map(|chunk| chunk.map_err(std::io::Error::other));
        builder.body(Body::from_stream(stream)).unwrap_or_else(|_| {
            (StatusCode::BAD_GATEWAY, Json(json!({"error": "构造上游响应失败"}))).into_response()
        })
    }
}

async fn healthz() -> Json<serde_json::Value> {
    Json(json!({"status": "ok"}))
}

async fn proxy(
    State(gateway): State<Arc<ComputeGateway>>,
    method: Method,
    Path(path): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(error) = gateway.authorize(&headers) {
        return error.into_response();
    }
    gateway.forward(method, &path, &headers, body).await
}

/// 解析 `TOKEN=user_id:device_id,...` 形式的设备令牌配置。
pub fn parse_device_tokens(value: &str) -> Result<Vec<DeviceCredential>, &'static str> {
    let mut devices = Vec::new();
    for entry in value.split(',').map(str::trim).filter(|entry| !entry.is_empty()) {
        let (token, identity) = entry.split_once('=').ok_or("设备令牌条目必须是 TOKEN=user:device")?;
        let (user_id, device_id) = identity.split_once(':').ok_or("设备令牌身份必须是 user:device")?;
        if token.trim().is_empty() || user_id.trim().is_empty() || device_id.trim().is_empty() {
            return Err("设备令牌、用户 ID 与设备 ID 不能为空");
        }
        devices.push(DeviceCredential {
            token: token.trim().to_owned(),
            user_id: user_id.trim().to_owned(),
            device_id: device_id.trim().to_owned(),
        });
    }
    Ok(devices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::post;
    use serde_json::{json, Value};
    use std::sync::Mutex;

    async fn spawn(router: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
        let addr = listener.local_addr().expect("地址缺失");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        format!("http://{addr}")
    }

    type Seen = Arc<Mutex<Vec<(String, String)>>>;

    async fn mock_upstream() -> (String, Seen) {
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let router = Router::new()
            .route(
                "/v1/chat/completions",
                post(
                    |State(seen): State<Seen>, headers: HeaderMap, Json(body): Json<Value>| async move {
                        let auth = headers
                            .get(header::AUTHORIZATION)
                            .and_then(|value| value.to_str().ok())
                            .unwrap_or_default()
                            .to_owned();
                        seen.lock().unwrap().push((auth, body.to_string()));
                        Json(json!({
                            "id": "chatcmpl-test",
                            "choices": [{"message": {"role": "assistant", "content": "你好"}, "finish_reason": "stop"}]
                        }))
                    },
                ),
            )
            .route("/v1/models", get(|| async { Json(json!({"object": "list", "data": [{"id": "qwen-test"}]})) }))
            .route(
                "/v1/stream",
                post(|| async {
                    Response::builder()
                        .header(header::CONTENT_TYPE, "text/event-stream")
                        .body(Body::from("data: 第一段\n\ndata: [DONE]\n\n"))
                        .unwrap()
                }),
            )
            .with_state(seen.clone());
        (spawn(router).await, seen)
    }

    async fn gateway(upstream: &str) -> Arc<ComputeGateway> {
        let mut config = ComputeGatewayConfig::new(
            "user-1",
            upstream,
            vec![
                DeviceCredential {
                    token: "tok-phone".into(),
                    user_id: "user-1".into(),
                    device_id: "phone-1".into(),
                },
                DeviceCredential {
                    token: "tok-other".into(),
                    user_id: "user-2".into(),
                    device_id: "laptop-2".into(),
                },
            ],
        );
        config.upstream_api_key = Some("up-secret".into());
        Arc::new(ComputeGateway::new(config).expect("创建算力网关失败"))
    }

    #[tokio::test]
    async fn authorizes_owner_devices_and_forwards_requests() {
        let (upstream, seen) = mock_upstream().await;
        let gateway = gateway(&upstream).await;
        let base = spawn(gateway.router()).await;
        let client = reqwest::Client::new();

        let missing = client
            .post(format!("{base}/v1/chat/completions"))
            .json(&json!({"model": "qwen-test"}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(missing.status(), 401);
        let unknown = client
            .post(format!("{base}/v1/chat/completions"))
            .bearer_auth("not-a-token")
            .json(&json!({"model": "qwen-test"}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(unknown.status(), 401);
        let other_user = client
            .post(format!("{base}/v1/chat/completions"))
            .bearer_auth("tok-other")
            .json(&json!({"model": "qwen-test"}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(other_user.status(), 403);
        let other_device =
            client.get(format!("{base}/v1/models")).bearer_auth("tok-other").send().await.expect("请求失败");
        assert_eq!(other_device.status(), 403);

        let response = client
            .post(format!("{base}/v1/chat/completions"))
            .bearer_auth("tok-phone")
            .json(&json!({"model": "qwen-test", "messages": [{"role": "user", "content": "hi"}]}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(response.status(), 200);
        let body: Value = response.json().await.expect("解析失败");
        assert_eq!(body["id"], "chatcmpl-test");
        let models =
            client.get(format!("{base}/v1/models")).bearer_auth("tok-phone").send().await.expect("请求失败");
        assert_eq!(models.status(), 200);
        let models: Value = models.json().await.expect("解析失败");
        assert_eq!(models["data"][0]["id"], "qwen-test");

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1, "只有所有者设备的请求应到达上游");
        assert_eq!(seen[0].0, "Bearer up-secret", "上游鉴权由网关使用自己的密钥注入");
        assert!(seen[0].1.contains("qwen-test"));
    }

    #[tokio::test]
    async fn streaming_responses_pass_through() {
        let (upstream, _seen) = mock_upstream().await;
        let gateway = gateway(&upstream).await;
        let base = spawn(gateway.router()).await;
        let client = reqwest::Client::new();
        let response = client
            .post(format!("{base}/v1/stream"))
            .bearer_auth("tok-phone")
            .json(&json!({"model": "qwen-test", "stream": true}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(response.status(), 200);
        assert!(response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .starts_with("text/event-stream"));
        let text = response.text().await.expect("读取响应失败");
        assert!(text.contains("第一段"));
        assert!(text.contains("[DONE]"));
    }

    #[tokio::test]
    async fn health_and_token_parser() {
        let upstream = "http://127.0.0.1:1".to_owned();
        let gateway = gateway(&upstream).await;
        let base = spawn(gateway.router()).await;
        let response = reqwest::get(format!("{base}/healthz")).await.expect("请求失败");
        assert_eq!(response.status(), 200);

        let parsed = parse_device_tokens("tok-a=user-1:phone, tok-b=user-1:tablet").expect("解析失败");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].device_id, "phone");
        assert!(parse_device_tokens("bad-entry").is_err());
        assert!(parse_device_tokens("tok=useronly").is_err());
        assert!(parse_device_tokens("=user:id").is_err());
    }

    #[test]
    fn duplicate_device_tokens_are_rejected() {
        let config = ComputeGatewayConfig::new(
            "user-1",
            "http://127.0.0.1:11434",
            vec![
                DeviceCredential { token: "dup".into(), user_id: "user-1".into(), device_id: "a".into() },
                DeviceCredential { token: "dup".into(), user_id: "user-1".into(), device_id: "b".into() },
            ],
        );
        assert!(matches!(ComputeGateway::new(config), Err(ComputeGatewayError::DuplicateToken(_))));
    }
}
