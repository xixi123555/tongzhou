//! tz-agent 参考 Agent CLI：通过 MCP stdio 工具箱调用本机/远端动作服务执行一次自然语言任务。
//!
//! 环境变量：
//! - `TZ_LLM_PROVIDER`：`ollama`（默认）/`openai`/`anthropic`
//! - `TZ_LLM_MODEL`：模型名（默认 `qwen2.5:7b`）
//! - `TZ_LLM_BASE_URL` / `TZ_LLM_API_KEY`：OpenAI 兼容端点与密钥（openai 时使用）
//! - `ANTHROPIC_API_KEY`：Anthropic 密钥
//! - `TZ_MCP_COMMAND`：MCP Server 可执行文件（默认 `tz-mcp-server`），`TZ_MCP_ARGS` 可选空白分隔参数
//! - `TZ_AGENT_MAX_STEPS`：最大步数（默认 20）
//! - `TZ_AGENT_SESSION_ID`：可选已知会话 ID（通常由 Agent 调用 tz_start_session 后自动提取）
//! - 指令来自第一个命令行参数或 `TZ_AGENT_INSTRUCTION`

use std::sync::Arc;
use tz_agent::{Agent, AgentConfig, McpStdioToolbox};
use tz_llm::{AnthropicProvider, LlmProvider, OpenAiProvider};

fn build_llm() -> Result<(Arc<dyn LlmProvider>, String), String> {
    let provider = std::env::var("TZ_LLM_PROVIDER").unwrap_or_else(|_| "ollama".into());
    let model = std::env::var("TZ_LLM_MODEL").unwrap_or_else(|_| "qwen2.5:7b".into());
    let llm: Arc<dyn LlmProvider> = match provider.as_str() {
        "openai" | "openai-compatible" => {
            let base =
                std::env::var("TZ_LLM_BASE_URL").unwrap_or_else(|_| "https://api.openai.com/v1".into());
            let key = std::env::var("TZ_LLM_API_KEY").ok().filter(|key| !key.is_empty());
            Arc::new(OpenAiProvider::new(base, key, model.clone()).map_err(|error| error.to_string())?)
        }
        "anthropic" => {
            let key = std::env::var("ANTHROPIC_API_KEY").map_err(|_| "缺少 ANTHROPIC_API_KEY".to_owned())?;
            Arc::new(AnthropicProvider::new(key, model.clone()).map_err(|error| error.to_string())?)
        }
        "ollama" | "" => {
            let base =
                std::env::var("TZ_LLM_BASE_URL").unwrap_or_else(|_| "http://127.0.0.1:11434/v1".into());
            Arc::new(OpenAiProvider::new(base, None, model.clone()).map_err(|error| error.to_string())?)
        }
        other => return Err(format!("未知 TZ_LLM_PROVIDER: {other}")),
    };
    Ok((llm, model))
}

#[tokio::main]
async fn main() {
    let crash_dir = std::env::var_os("TZ_CRASH_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("remotefuture-crash"));
    tz_release::install_panic_hook(crash_dir);
    let instruction = std::env::args().nth(1).or_else(|| std::env::var("TZ_AGENT_INSTRUCTION").ok());
    let Some(instruction) = instruction.filter(|value| !value.trim().is_empty()) else {
        eprintln!("用法：tz-agent <指令>（或设置 TZ_AGENT_INSTRUCTION）");
        std::process::exit(2);
    };
    let (llm, model) = match build_llm() {
        Ok(value) => value,
        Err(error) => {
            eprintln!("LLM Provider 初始化失败: {error}");
            std::process::exit(2);
        }
    };
    let command = std::env::var("TZ_MCP_COMMAND").unwrap_or_else(|_| "tz-mcp-server".into());
    let args: Vec<String> =
        std::env::var("TZ_MCP_ARGS").unwrap_or_default().split_whitespace().map(str::to_owned).collect();
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let toolbox = match McpStdioToolbox::spawn(&command, &arg_refs) {
        Ok(toolbox) => toolbox,
        Err(error) => {
            eprintln!("启动 MCP 工具箱失败（TZ_MCP_COMMAND={command}）: {error}");
            std::process::exit(2);
        }
    };
    let max_steps =
        std::env::var("TZ_AGENT_MAX_STEPS").ok().and_then(|value| value.parse::<u32>().ok()).unwrap_or(20);
    let config = AgentConfig {
        max_steps,
        model: Some(model.clone()),
        session_id: std::env::var("TZ_AGENT_SESSION_ID").ok().filter(|value| !value.is_empty()),
        ..AgentConfig::default()
    };
    let mut agent = Agent::new(llm, Box::new(toolbox), config);
    match agent.run(&instruction).await {
        Ok(outcome) => {
            for step in &outcome.steps {
                eprintln!(
                    "步骤 {}：工具={} 结果={}",
                    step.step,
                    step.tool_calls.iter().map(|call| call.name.as_str()).collect::<Vec<_>>().join(","),
                    step.tool_results.join(" | ").chars().take(300).collect::<String>()
                );
            }
            println!("{}", outcome.summary);
            if !outcome.success {
                std::process::exit(1);
            }
        }
        Err(error) => {
            eprintln!("Agent 运行失败: {error}");
            std::process::exit(1);
        }
    }
}
