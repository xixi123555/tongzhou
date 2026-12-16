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
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self { max_steps: 20, model: None, max_tokens: Some(2048), temperature: Some(0.0) }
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
        "你是 remoteFuture 的电脑操作助手。必须先调用 observe 查看当前界面，再按步骤调用动作工具；\
         每次动作后检查返回的观测与审计结果，失败时调整策略而不是重复同一动作。\
         任务完成或确认无法完成后调用 finish，并用简洁中文说明结果。不要臆造未看到的界面元素；\
         只使用 observe 返回的元素 ref，界面变化后重新 observe。"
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
                let result = match self.toolbox.call_tool(&call.name, &call.arguments) {
                    Ok(result) => result,
                    Err(error) => format!("工具调用失败：{error}"),
                };
                results.push(result.clone());
                messages.push(ChatMessage::tool_result(call.id.clone(), call.name.clone(), result));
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
