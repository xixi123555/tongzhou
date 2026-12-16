//! 参考 Agent 的 MCP 工具箱：通过 stdio 启动 `tz-mcp-server`，按 JSON-RPC 调用工具。

use super::AgentToolbox;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use tz_llm::ToolDefinition;

/// 基于 stdio 的 MCP 客户端工具箱。
pub struct McpStdioToolbox {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    tools: Vec<ToolDefinition>,
    next_id: u64,
}

impl McpStdioToolbox {
    /// 启动 MCP Server 并完成 initialize 与 tools/list 握手。
    pub fn spawn(program: &str, args: &[&str]) -> Result<Self, String> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| format!("启动 MCP Server 失败: {error}"))?;
        let stdin = child.stdin.take().ok_or_else(|| "无法获取 MCP stdin".to_owned())?;
        let stdout = child.stdout.take().ok_or_else(|| "无法获取 MCP stdout".to_owned())?;
        let mut toolbox =
            Self { child, stdin, stdout: BufReader::new(stdout), tools: Vec::new(), next_id: 1 };
        toolbox.request(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "remoteFuture-agent", "version": env!("CARGO_PKG_VERSION") }
            }),
        )?;
        toolbox.notify("notifications/initialized", json!({}))?;
        let response = toolbox.request("tools/list", json!({}))?;
        let tools = response
            .get("tools")
            .and_then(Value::as_array)
            .ok_or_else(|| "tools/list 响应缺少 tools".to_owned())?
            .iter()
            .map(|tool| ToolDefinition {
                name: tool.get("name").and_then(Value::as_str).unwrap_or_default().to_owned(),
                description: tool.get("description").and_then(Value::as_str).unwrap_or_default().to_owned(),
                parameters: tool
                    .get("inputSchema")
                    .cloned()
                    .unwrap_or_else(|| json!({"type":"object","properties":{}})),
            })
            .collect();
        toolbox.tools = tools;
        Ok(toolbox)
    }

    fn write_message(&mut self, message: &Value) -> Result<(), String> {
        let encoded = serde_json::to_string(message).map_err(|error| error.to_string())?;
        self.stdin
            .write_all(encoded.as_bytes())
            .and_then(|_| self.stdin.write_all(b"\n"))
            .and_then(|_| self.stdin.flush())
            .map_err(|error| format!("写入 MCP 请求失败: {error}"))
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.write_message(&json!({"jsonrpc":"2.0","method":method,"params":params}))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        self.write_message(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        loop {
            let mut line = String::new();
            let read =
                self.stdout.read_line(&mut line).map_err(|error| format!("读取 MCP 响应失败: {error}"))?;
            if read == 0 {
                return Err("MCP Server 提前退出".into());
            }
            if line.trim().is_empty() {
                continue;
            }
            let response: Value = serde_json::from_str(&line).map_err(|error| error.to_string())?;
            if response.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = response.get("error") {
                return Err(format!("MCP 错误: {error}"));
            }
            return response.get("result").cloned().ok_or_else(|| "MCP 响应缺少 result".into());
        }
    }
}

impl AgentToolbox for McpStdioToolbox {
    fn tools(&self) -> Vec<ToolDefinition> {
        self.tools.clone()
    }

    fn call_tool(&mut self, name: &str, arguments: &Value) -> Result<String, String> {
        let result = self.request("tools/call", json!({"name": name, "arguments": arguments}))?;
        let is_error = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
        let text = result
            .get("content")
            .and_then(Value::as_array)
            .map(|content| {
                content
                    .iter()
                    .filter_map(|item| item.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        if is_error {
            Err(text)
        } else {
            Ok(text)
        }
    }
}

impl Drop for McpStdioToolbox {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
