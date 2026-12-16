//! 参考 Agent 循环：观测 → 规划 → 动作 → 校验，基于 LLM 工具调用驱动外部工具箱
//! （生产环境接 MCP 客户端 / REST 网关，测试可注入脚本化实现）。
//!
//! 循环遵循：系统提示中先 `observe` 看清当前界面，每次动作后读取返回的观测增量与审计信息；
//! 完成时调用 `finish`；达到最大步数则失败返回，避免无限操作。

pub mod mcp;
pub use mcp::McpStdioToolbox;

use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tz_llm::{ChatMessage, LlmError, LlmProvider, LlmRequest, LlmResponse, Role, ToolCall, ToolDefinition};

/// Agent 运行配置。
#[derive(Debug, Clone)]
pub struct AgentConfig {
    pub max_steps: u32,
    pub model: Option<String>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
    /// 已知会话 ID（可选）；否则从 tz_start_session 的工具结果中提取。
    pub session_id: Option<String>,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self { max_steps: 20, model: None, max_tokens: Some(2048), temperature: Some(0.0), session_id: None }
    }
}

/// Agent 工具箱：提供可调用工具列表，并执行 `observe`/`act` 等工具。
pub trait AgentToolbox {
    fn tools(&self) -> Vec<ToolDefinition>;
    fn call_tool(&mut self, name: &str, arguments: &Value) -> Result<String, String>;
}

#[derive(Debug, Clone)]
pub struct AgentStep {
    pub step: u32,
    pub assistant_text: String,
    pub tool_calls: Vec<ToolCall>,
    pub tool_results: Vec<String>,
}

/// 运行结果。
#[derive(Debug, Clone)]
pub struct AgentOutcome {
    pub success: bool,
    pub summary: String,
    pub steps: Vec<AgentStep>,
}

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("LLM 调用失败: {0}")]
    Llm(#[from] LlmError),
    #[error("工具箱调用失败: {0}")]
    Toolbox(String),
}

fn tool_result_is_failure(result: &str) -> bool {
    if result.starts_with("工具调用失败") {
        return true;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(result) else { return false };
    let status = value
        .get("status")
        .and_then(serde_json::Value::as_str)
        .or_else(|| value.pointer("/result/status").and_then(serde_json::Value::as_str));
    matches!(status, Some(status) if status.starts_with("ACT_STATUS_") && status != "ACT_STATUS_OK")
}

/// 参考 Agent。
pub struct Agent {
    llm: Arc<dyn LlmProvider>,
    toolbox: Box<dyn AgentToolbox>,
    config: AgentConfig,
}

impl Agent {
    pub fn new(llm: Arc<dyn LlmProvider>, toolbox: Box<dyn AgentToolbox>, config: AgentConfig) -> Self {
        Self { llm, toolbox, config }
    }

    pub fn system_prompt() -> &'static str {
        "你是 remoteFuture 的电脑操作助手。若工具列表包含 tz_start_session，请先调用它开始会话，\
         记住返回的 sessionId，并在后续所有工具参数中携带同一个 sessionId；任务结束前尽量调用 tz_end_session。\
         每次动作前先调用 tz_observe 查看当前界面；只使用 tz_observe 返回的 snapshot_id 与元素 ref，\
         界面变化后重新 tz_observe。使用 tz_act 执行动作并检查返回的审计与状态；\
         遇到 STALE_REF 时重新观测并按 suggestions 更新引用；遇到验证码/登录/需要用户决定时调用 tz_request_handoff。\
         工具连续失败两次会请求人工接管，你也可以在确认无法完成时调用 finish 并说明原因。\
         不要臆造未看到的界面元素；任务完成时调用 finish，用简洁中文说明结果。"
    }

    fn finish_tool() -> ToolDefinition {
        ToolDefinition {
            name: "finish".into(),
            description: "结束任务并返回结果摘要".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "summary": { "type": "string", "description": "任务完成情况摘要" },
                    "success": { "type": "boolean", "description": "任务是否成功完成" }
                },
                "required": ["summary", "success"]
            }),
        }
    }

    /// 执行任务。`instruction` 为自然语言指令。
    pub async fn run(&mut self, instruction: &str) -> Result<AgentOutcome, AgentError> {
        let mut tools = self.toolbox.tools();
        if !tools.iter().any(|tool| tool.name == "finish") {
            tools.push(Self::finish_tool());
        }
        let mut messages = vec![
            ChatMessage::system(Self::system_prompt()),
            ChatMessage::user(format!("任务：{instruction}\n当前时间：{}", now_ms())),
        ];
        let handoff_tool = if tools.iter().any(|tool| tool.name == "tz_request_handoff") {
            Some("tz_request_handoff")
        } else if tools.iter().any(|tool| tool.name == "handoff") {
            Some("handoff")
        } else {
            None
        };
        let mut session_id = self.config.session_id.clone();
        let mut consecutive_failures = 0u32;
        let mut steps = Vec::new();
        for step in 1..=self.config.max_steps {
            let request = LlmRequest {
                model: self.config.model.clone(),
                messages: messages.clone(),
                tools: tools.clone(),
                max_tokens: self.config.max_tokens,
                temperature: self.config.temperature,
            };
            let response: LlmResponse = self.llm.complete(&request).await?;
            if response.tool_calls.is_empty() {
                let summary = if response.content.trim().is_empty() {
                    "模型未返回内容".to_owned()
                } else {
                    response.content.trim().to_owned()
                };
                let step_record = AgentStep {
                    step,
                    assistant_text: summary.clone(),
                    tool_calls: Vec::new(),
                    tool_results: Vec::new(),
                };
                steps.push(step_record);
                return Ok(AgentOutcome { success: !summary.is_empty(), summary, steps });
            }
            let assistant_text = response.content.clone();
            messages.push(ChatMessage {
                role: Role::Assistant,
                content: assistant_text.clone(),
                tool_calls: response.tool_calls.clone(),
                tool_call_id: None,
                name: None,
                images: Vec::new(),
            });
            let mut results = Vec::new();
            let mut finished: Option<(String, bool)> = None;
            for call in &response.tool_calls {
                if call.name == "finish" {
                    let summary = call
                        .arguments
                        .get("summary")
                        .and_then(Value::as_str)
                        .unwrap_or("任务完成")
                        .to_owned();
                    let success = call.arguments.get("success").and_then(Value::as_bool).unwrap_or(true);
                    finished = Some((summary.clone(), success));
                    results.push(format!("已结束任务：{summary}"));
                    messages.push(ChatMessage::tool_result(call.id.clone(), call.name.clone(), "已结束任务"));
                    continue;
                }
                let call_result = self.toolbox.call_tool(&call.name, &call.arguments);
                let failed = match &call_result {
                    Ok(result) => tool_result_is_failure(result),
                    Err(_) => true,
                };
                let result = match call_result {
                    Ok(result) => {
                        if call.name == "tz_start_session" || call.name == "start_session" {
                            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&result) {
                                if let Some(found) =
                                    value.get("sessionId").and_then(serde_json::Value::as_str)
                                {
                                    session_id = Some(found.to_owned());
                                }
                            }
                        }
                        result
                    }
                    Err(error) => format!("工具调用失败：{error}"),
                };
                results.push(result.clone());
                messages.push(ChatMessage::tool_result(call.id.clone(), call.name.clone(), result));
                if failed && !call.name.contains("handoff") {
                    consecutive_failures += 1;
                } else if !failed {
                    consecutive_failures = 0;
                }
                if consecutive_failures >= 2 && !finished.is_some() {
                    if let Some(handoff_tool) = handoff_tool {
                        let handoff_args = json!({
                            "sessionId": session_id.clone().unwrap_or_default(),
                            "reason": "tool_failures",
                            "message": "连续两次工具执行失败，请人工接管",
                            "taskId": "agent"
                        });
                        let handoff_result = match self.toolbox.call_tool(handoff_tool, &handoff_args) {
                            Ok(result) => result,
                            Err(error) => format!("请求接管失败：{error}"),
                        };
                        results.push(format!("已请求人工接管：{handoff_result}"));
                        finished = Some(("连续两次工具执行失败，已请求人工接管".into(), false));
                    }
                }
            }
            steps.push(AgentStep {
                step,
                assistant_text,
                tool_calls: response.tool_calls,
                tool_results: results,
            });
            if let Some((summary, success)) = finished {
                return Ok(AgentOutcome { success, summary, steps });
            }
            // 给被控端/网络一点喘息时间，避免快速循环打满模型配额。
            if step < self.config.max_steps {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        Ok(AgentOutcome {
            success: false,
            summary: format!("达到最大步数 {} 仍未完成", self.config.max_steps),
            steps,
        })
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    struct ScriptedLlm {
        responses: Mutex<VecDeque<LlmResponse>>,
        requests: Mutex<Vec<LlmRequest>>,
    }

    #[async_trait]
    impl LlmProvider for ScriptedLlm {
        fn name(&self) -> &str {
            "scripted"
        }

        async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
            self.requests.lock().unwrap().push(request.clone());
            self.responses.lock().unwrap().pop_front().ok_or_else(|| LlmError::Parse("脚本已耗尽".into()))
        }
    }

    struct FakeToolbox {
        tools: Vec<ToolDefinition>,
        calls: Vec<(String, Value)>,
    }

    impl AgentToolbox for FakeToolbox {
        fn tools(&self) -> Vec<ToolDefinition> {
            self.tools.clone()
        }

        fn call_tool(&mut self, name: &str, arguments: &Value) -> Result<String, String> {
            self.calls.push((name.to_owned(), arguments.clone()));
            match name {
                "observe" => {
                    Ok("[window w1 \"打印机\" focused]\n  [e1 button \"添加打印机\" @0.5,0.2]".into())
                }
                "act" => Ok("{\"status\":\"OK\",\"audit_record_id\":\"aud-1\"}".into()),
                "tz_start_session" => Ok("{\"sessionId\":\"s-test\",\"deviceId\":\"local\"}".into()),
                "tz_observe" => {
                    Ok("[window w1 \"打印机\" focused]\n  [e1 button \"添加打印机\" @0.5,0.2]".into())
                }
                "tz_act" => {
                    Ok("{\"result\":{\"status\":\"ACT_STATUS_OK\",\"auditRecordId\":\"aud-1\"}}".into())
                }
                "tz_request_handoff" => Ok("{\"accepted\":true}".into()),
                other => Err(format!("未知工具 {other}")),
            }
        }
    }

    fn tool_call(id: &str, name: &str, arguments: Value) -> ToolCall {
        ToolCall { id: id.into(), name: name.into(), arguments }
    }

    fn toolbox() -> FakeToolbox {
        FakeToolbox {
            tools: vec![
                ToolDefinition {
                    name: "observe".into(),
                    description: "观测当前界面".into(),
                    parameters: json!({"type":"object","properties":{}}),
                },
                ToolDefinition {
                    name: "act".into(),
                    description: "执行动作".into(),
                    parameters: json!({"type":"object","properties":{"action":{"type":"object"}}}),
                },
            ],
            calls: Vec::new(),
        }
    }

    #[tokio::test]
    async fn agent_observes_acts_and_finishes() {
        let llm = Arc::new(ScriptedLlm {
            responses: Mutex::new(VecDeque::from(vec![
                LlmResponse {
                    content: "先看界面".into(),
                    tool_calls: vec![tool_call("c1", "observe", json!({}))],
                    finish_reason: "tool_calls".into(),
                },
                LlmResponse {
                    content: "点击添加打印机".into(),
                    tool_calls: vec![tool_call(
                        "c2",
                        "act",
                        json!({"action": {"kind": "click", "ref": "e1"}}),
                    )],
                    finish_reason: "tool_calls".into(),
                },
                LlmResponse {
                    content: String::new(),
                    tool_calls: vec![tool_call(
                        "c3",
                        "finish",
                        json!({"summary":"已打开添加打印机窗口","success":true}),
                    )],
                    finish_reason: "tool_calls".into(),
                },
            ])),
            requests: Mutex::new(Vec::new()),
        });
        let mut agent = Agent::new(llm.clone(), Box::new(toolbox()), AgentConfig::default());
        let outcome = agent.run("帮我添加打印机").await.expect("运行失败");
        assert!(outcome.success);
        assert_eq!(outcome.summary, "已打开添加打印机窗口");
        assert_eq!(outcome.steps.len(), 3);
        assert_eq!(outcome.steps[0].tool_calls[0].name, "observe");
        assert!(outcome.steps[0].tool_results[0].contains("添加打印机"));
        let requests = llm.requests.lock().unwrap();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[0].messages[0].role, Role::System);
        assert!(requests[0].messages[1].content.starts_with("任务：帮我添加打印机\n当前时间："));
        assert!(requests[0].tools.iter().any(|tool| tool.name == "finish"));
        assert!(requests[2].messages.iter().any(|message| message.role == Role::Tool));
    }

    #[tokio::test]
    async fn agent_requests_handoff_after_two_failures() {
        struct FailingToolbox {
            calls: Vec<(String, Value)>,
        }
        impl AgentToolbox for FailingToolbox {
            fn tools(&self) -> Vec<ToolDefinition> {
                vec![
                    ToolDefinition {
                        name: "tz_start_session".into(),
                        description: "开始会话".into(),
                        parameters: json!({"type":"object","properties":{}}),
                    },
                    ToolDefinition {
                        name: "tz_act".into(),
                        description: "执行动作".into(),
                        parameters: json!({"type":"object","properties":{}}),
                    },
                    ToolDefinition {
                        name: "tz_request_handoff".into(),
                        description: "请求接管".into(),
                        parameters: json!({"type":"object","properties":{}}),
                    },
                ]
            }
            fn call_tool(&mut self, name: &str, arguments: &Value) -> Result<String, String> {
                self.calls.push((name.to_owned(), arguments.clone()));
                match name {
                    "tz_start_session" => Ok("{\"sessionId\":\"s-test\"}".into()),
                    "tz_act" => Err("动作执行失败".into()),
                    "tz_request_handoff" => Ok("{\"accepted\":true}".into()),
                    other => Err(format!("未知工具 {other}")),
                }
            }
        }
        let llm = Arc::new(ScriptedLlm {
            responses: Mutex::new(VecDeque::from(vec![
                LlmResponse {
                    content: String::new(),
                    tool_calls: vec![tool_call("c1", "tz_start_session", json!({}))],
                    finish_reason: "tool_calls".into(),
                },
                LlmResponse {
                    content: String::new(),
                    tool_calls: vec![tool_call("c2", "tz_act", json!({"sessionId":"s-test"}))],
                    finish_reason: "tool_calls".into(),
                },
                LlmResponse {
                    content: String::new(),
                    tool_calls: vec![tool_call("c3", "tz_act", json!({"sessionId":"s-test"}))],
                    finish_reason: "tool_calls".into(),
                },
            ])),
            requests: Mutex::new(Vec::new()),
        });
        let mut agent =
            Agent::new(llm, Box::new(FailingToolbox { calls: Vec::new() }), AgentConfig::default());
        let outcome = agent.run("执行测试").await.expect("运行失败");
        assert!(!outcome.success);
        assert!(outcome.summary.contains("已请求人工接管"));
        assert_eq!(outcome.steps.len(), 3);
        assert!(outcome.steps[2].tool_results.iter().any(|result| result.contains("已请求人工接管")));
    }

    #[tokio::test]
    async fn agent_finishes_with_text_when_no_tool_calls() {
        let llm = Arc::new(ScriptedLlm {
            responses: Mutex::new(VecDeque::from(vec![LlmResponse {
                content: "已经完成".into(),
                tool_calls: vec![],
                finish_reason: "stop".into(),
            }])),
            requests: Mutex::new(Vec::new()),
        });
        let mut agent = Agent::new(llm, Box::new(toolbox()), AgentConfig::default());
        let outcome = agent.run("简单任务").await.expect("运行失败");
        assert!(outcome.success);
        assert_eq!(outcome.summary, "已经完成");
        assert_eq!(outcome.steps.len(), 1);
    }

    #[tokio::test]
    async fn agent_fails_after_max_steps() {
        let llm = Arc::new(ScriptedLlm {
            responses: Mutex::new(VecDeque::from(vec![LlmResponse {
                content: String::new(),
                tool_calls: vec![tool_call("c1", "observe", json!({}))],
                finish_reason: "tool_calls".into(),
            }])),
            requests: Mutex::new(Vec::new()),
        });
        // 最多 2 步、只有 1 个脚本响应：第二次 LLM 调用会报错，验证步骤上限与错误传播。
        let mut agent = Agent::new(
            llm.clone(),
            Box::new(toolbox()),
            AgentConfig { max_steps: 1, ..AgentConfig::default() },
        );
        let outcome = agent.run("永远观察").await.expect("运行失败");
        assert!(!outcome.success);
        assert!(outcome.summary.contains("最大步数"));
        assert_eq!(outcome.steps.len(), 1);
    }

    #[tokio::test]
    async fn unknown_tool_error_is_returned_to_model() {
        let llm = Arc::new(ScriptedLlm {
            responses: Mutex::new(VecDeque::from(vec![
                LlmResponse {
                    content: String::new(),
                    tool_calls: vec![tool_call("c1", "not_a_tool", json!({}))],
                    finish_reason: "tool_calls".into(),
                },
                LlmResponse {
                    content: String::new(),
                    tool_calls: vec![tool_call(
                        "c2",
                        "finish",
                        json!({"summary":"无法完成","success":false}),
                    )],
                    finish_reason: "tool_calls".into(),
                },
            ])),
            requests: Mutex::new(Vec::new()),
        });
        let mut agent = Agent::new(llm.clone(), Box::new(toolbox()), AgentConfig::default());
        let outcome = agent.run("测试").await.expect("运行失败");
        assert!(!outcome.success);
        assert_eq!(outcome.summary, "无法完成");
        let requests = llm.requests.lock().unwrap();
        assert!(requests[1]
            .messages
            .iter()
            .any(|message| message.role == Role::Tool && message.content.contains("工具调用失败")));
    }
}
