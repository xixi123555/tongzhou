//! B1.2 一致性测试（MCP 形态）：通过 MCP 的 tz_act 工具向真实 REST 网关发送 150 个 ActRequest。
//! 需要环境变量 TZ_CONFORMANCE_URL 指向 tz-gateway-conformance；未设置时跳过（直接返回）。

use serde_json::{json, Value};
use std::sync::Arc;
use tz_mcp_server::{GatewayHttpBackend, McpBackend, McpServer};
use tz_types::tz::action::v1::ActRequest;
use tz_types::tz::gateway::v1::RequestHandoffRequest;

struct SkipBackend;

#[async_trait::async_trait]
impl McpBackend for SkipBackend {
    async fn observe(
        &self,
        _request: tz_types::tz::action::v1::ObserveRequest,
    ) -> Result<tz_types::tz::action::v1::Observation, String> {
        Err("skip".into())
    }
    async fn act(&self, _request: ActRequest) -> Result<tz_types::tz::action::v1::ActResult, String> {
        Err("skip".into())
    }
    async fn request_handoff(
        &self,
        _request: RequestHandoffRequest,
    ) -> Result<tz_types::tz::gateway::v1::RequestHandoffResponse, String> {
        Err("skip".into())
    }
}

#[tokio::test]
async fn mcp_tz_act_matches_conformance_contract_for_150_cases() {
    let Ok(base_url) = std::env::var("TZ_CONFORMANCE_URL") else {
        eprintln!("跳过 MCP 一致性测试：未设置 TZ_CONFORMANCE_URL");
        return;
    };
    let token = std::env::var("TZ_CONFORMANCE_TOKEN").unwrap_or_else(|_| "tz-conformance-token".into());
    let backend = GatewayHttpBackend::new(base_url, token).expect("创建网关后端失败");
    let server = Arc::new(McpServer::new(backend));
    let start = server
        .handle_message(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"tz_start_session","arguments":{}}}))
        .await
        .expect("MCP 无响应");
    let session_id =
        start["result"]["structuredContent"]["sessionId"].as_str().expect("缺少 sessionId").to_owned();
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../../proto/conformance/act_requests.json"))
            .expect("读取一致性用例失败");
    assert_eq!(cases.len(), 150);
    let mut id = 10;
    for case in cases {
        let intent = case["intent"].as_str().expect("缺少 intent").to_owned();
        let task_id = case["taskId"].as_str().expect("缺少 taskId").to_owned();
        let step = case["step"].as_u64().unwrap_or(0);
        let mut arguments = case;
        arguments["sessionId"] = Value::String(session_id.clone());
        id += 1;
        let response = server
            .handle_message(json!({
                "jsonrpc":"2.0","id":id,"method":"tools/call",
                "params":{"name":"tz_act","arguments":arguments}
            }))
            .await
            .expect("MCP 无响应");
        assert_eq!(response["result"]["isError"], false, "MCP 调用失败: {response}");
        let structured = &response["result"]["structuredContent"];
        assert_eq!(structured["result"]["status"], "ACT_STATUS_OK");
        assert_eq!(structured["result"]["message"], format!("conformance:{intent}"));
        assert_eq!(structured["result"]["auditRecordId"], format!("aud:{task_id}:{step}:{intent}"));
    }
    let _ = SkipBackend;
    let _ = server;
}
