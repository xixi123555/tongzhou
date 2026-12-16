//! MCP 工具/资源一致性测试（P3-5 conformance）：通过 HTTP JSON-RPC 入口验证 8 个 tz_* 工具、
//! 会话时间线/截图资源与典型错误；供后续 2 个 MCP 客户端手工验证复用同一套断言。

use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;
use tz_mcp_server::{http_router, GatewayHttpBackend};
use tz_mcp_server::{McpBackend, McpServer, PROTOCOL_VERSION};
use tz_types::tz::action::v1::{ActRequest, ActResult, ActStatus, Observation, ObserveRequest};
use tz_types::tz::gateway::v1::{RequestHandoffRequest, RequestHandoffResponse};

struct ConformanceBackend;

#[async_trait]
impl McpBackend for ConformanceBackend {
    async fn observe(&self, request: ObserveRequest) -> Result<Observation, String> {
        Ok(Observation {
            snapshot_id: format!("snap-{}", request.session_id),
            compact_text: "[window w1 \"Conformance\" focused]".into(),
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
            audit_record_id: "aud-conformance".into(),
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

struct Client {
    base: String,
    http: reqwest::Client,
    next_id: u64,
}

impl Client {
    async fn start() -> Self {
        let server = Arc::new(McpServer::new(ConformanceBackend));
        let router = http_router(server, "conformance-token".into());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
        let address = listener.local_addr().expect("地址缺失");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Self { base: format!("http://{address}/mcp"), http: reqwest::Client::new(), next_id: 0 }
    }

    async fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let response = self
            .http
            .post(&self.base)
            .bearer_auth("conformance-token")
            .json(&json!({"jsonrpc":"2.0","id":self.next_id,"method":method,"params":params}))
            .send()
            .await
            .expect("HTTP 请求失败");
        assert_eq!(response.status(), 200, "JSON-RPC 请求应返回 200");
        response.json().await.expect("响应不是 JSON")
    }

    async fn call(&mut self, name: &str, arguments: Value) -> Value {
        self.rpc("tools/call", json!({"name":name,"arguments":arguments})).await
    }
}

fn text_json(response: &Value) -> Value {
    serde_json::from_str(response["result"]["content"][0]["text"].as_str().expect("缺少 content text"))
        .expect("content 不是 JSON")
}

#[tokio::test]
async fn conformance_http_auth_and_protocol_handshake() {
    let _ = GatewayHttpBackend::new("http://127.0.0.1:1", "x").expect("创建后端失败");
    let mut client = Client::start().await;
    let unauthorized = client
        .http
        .post(&client.base)
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}))
        .send()
        .await
        .expect("请求失败");
    assert_eq!(unauthorized.status(), 401);
    let initialize = client.rpc("initialize", json!({})).await;
    assert_eq!(initialize["result"]["protocolVersion"], PROTOCOL_VERSION);
    assert!(initialize["result"]["capabilities"]["tools"].is_object());
    assert!(initialize["result"]["capabilities"]["resources"].is_object());
    let ping = client.rpc("ping", json!({})).await;
    assert_eq!(ping["result"], json!({}));
    let unknown = client.rpc("nope", json!({})).await;
    assert_eq!(unknown["error"]["code"], -32601);
}

#[tokio::test]
async fn conformance_tool_schemas_and_device_listing() {
    let mut client = Client::start().await;
    let listed = client.rpc("tools/list", json!({})).await;
    let tools = listed["result"]["tools"].as_array().expect("缺少 tools");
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
    for tool in tools {
        assert!(!tool["description"].as_str().unwrap_or_default().trim().is_empty());
        assert!(tool["inputSchema"].is_object(), "工具 {} 缺少 inputSchema", tool["name"]);
    }
    let devices = text_json(&client.call("tz_list_devices", json!({})).await);
    assert_eq!(devices["devices"][0]["online"], true);
    let start = text_json(&client.call("tz_start_session", json!({"deviceId":"device-1"})).await);
    assert_eq!(start["deviceId"], "device-1");
    assert!(start["sessionId"].as_str().is_some());
}

#[tokio::test]
async fn conformance_session_tools_timeline_and_errors() {
    let mut client = Client::start().await;
    let before_start = client.call("tz_observe", json!({"sessionId":"missing"})).await;
    assert_eq!(before_start["result"]["isError"], true);
    let bad_arguments =
        client.rpc("tools/call", json!({"name":"tz_act","arguments":{"sessionId":123}})).await;
    assert_eq!(bad_arguments["error"]["code"], -32602);

    let session_id = text_json(&client.call("tz_start_session", json!({})).await)["sessionId"]
        .as_str()
        .expect("缺少 sessionId")
        .to_owned();
    let observe = client.call("tz_observe", json!({"sessionId": session_id})).await;
    assert_eq!(observe["result"]["isError"], false);
    let observation = text_json(&observe);
    assert_eq!(observation["observation"]["snapshotId"], format!("snap-{session_id}"));

    let act = client
        .call(
            "tz_act",
            json!({
                "sessionId": session_id,
                "intent": "click",
                "action": {"click": {"target": {"point": {"x": 0.5, "y": 0.5}}}}
            }),
        )
        .await;
    assert_eq!(act["result"]["isError"], false);
    let act_result = text_json(&act);
    assert_eq!(act_result["result"]["status"], "ACT_STATUS_OK");
    assert_eq!(act_result["result"]["auditRecordId"], "aud-conformance");

    let wait = client
        .call(
            "tz_wait_for",
            json!({
                "sessionId": session_id,
                "condition": {"textAppears": {"text": "完成"}},
                "timeoutMs": 1000
            }),
        )
        .await;
    assert_eq!(wait["result"]["isError"], false);
    let invalid_wait = client.call("tz_wait_for", json!({"sessionId": session_id, "condition": "bad"})).await;
    assert_eq!(invalid_wait["error"]["code"], -32602);

    let transfer = client
        .call(
            "tz_transfer_file",
            json!({
                "sessionId": session_id,
                "direction": "upload",
                "localPath": "/tmp/source.txt",
                "remotePath": "/tmp/destination.txt"
            }),
        )
        .await;
    assert_eq!(transfer["result"]["isError"], false);
    let missing_transfer_path = client
        .call(
            "tz_transfer_file",
            json!({
                "sessionId": session_id,
                "direction": "upload",
                "localPath": "/tmp/source.txt"
            }),
        )
        .await;
    assert_eq!(missing_transfer_path["error"]["code"], -32602);

    let handoff = client
        .call(
            "tz_request_handoff",
            json!({
                "sessionId": session_id,
                "reason": "captcha",
                "message": "please complete"
            }),
        )
        .await;
    assert_eq!(handoff["result"]["isError"], false);
    assert_eq!(text_json(&handoff)["accepted"], true);

    let timeline =
        client.rpc("resources/read", json!({"uri": format!("tz://session/{session_id}/timeline")})).await;
    let timeline: Value =
        serde_json::from_str(timeline["result"]["contents"][0]["text"].as_str().expect("缺少 events 文本"))
            .expect("时间线不是 JSON");
    let events = timeline["events"].as_array().expect("缺少 events");
    for expected in ["session_started", "observe", "act", "wait_for", "transfer_file", "handoff"] {
        assert!(events.iter().any(|event| event["type"] == expected), "时间线缺少事件 {expected}");
    }
    let screenshot =
        client.rpc("resources/read", json!({"uri": format!("tz://session/{session_id}/screenshot")})).await;
    assert_eq!(screenshot["result"]["contents"][0]["blob"], "iVBORw==");
    let missing_resource =
        client.rpc("resources/read", json!({"uri": "tz://session/missing/timeline"})).await;
    assert_eq!(missing_resource["error"]["code"], -32002);

    let ended = client.call("tz_end_session", json!({"sessionId": session_id})).await;
    assert_eq!(ended["result"]["isError"], false);
    let after_end = client.call("tz_observe", json!({"sessionId": session_id})).await;
    assert_eq!(after_end["result"]["isError"], true);
    let repeat_end = client.call("tz_end_session", json!({"sessionId": session_id})).await;
    assert_eq!(text_json(&repeat_end)["alreadyEnded"], true);
}
