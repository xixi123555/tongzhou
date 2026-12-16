//! P7-3 / P6-2 的生产 StepExecutor 适配：把 Playbook 参数化步骤映射为网关 `/v1/act`
//! 请求，成功校验通过 `/v1/observe` 的 compact_text/元素名称匹配。属于同步接口；生产热路径
//! 如需异步可在外层使用 blocking 线程池。

use crate::repair::StepExecutor;
use crate::PlaybookStep;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use tz_types::protojson::{json_to_message, message_to_json};
use tz_types::tz::action::v1::action::Kind as ActionKind;
use tz_types::tz::action::v1::target::Locator;
use tz_types::tz::action::v1::wait_condition::Kind as WaitKind;
use tz_types::tz::action::v1::{
    ActRequest, ActStatus, Action, Click, ClipboardGet, ClipboardSet, Drag, ElementQuery, FileTransfer,
    FocusWindow, Invoke, KeyCombo, LaunchApp, ObserveRequest, RunCommand, Scroll, SetValue, Target,
    TextCondition, TypeText, WaitCondition, WaitFor,
};
use tz_types::tz::common::v1::Point;
use tz_types::tz::gateway::v1::{ActResponse, ObserveResponse};

/// 通过网关执行 Playbook 步骤的同步执行器。
pub struct GatewayStepExecutor {
    base_url: String,
    token: String,
    session_id: String,
    client: reqwest::blocking::Client,
    next_key: AtomicU64,
}

impl GatewayStepExecutor {
    pub fn new(
        base_url: impl Into<String>,
        token: impl Into<String>,
        session_id: impl Into<String>,
    ) -> Result<Self, String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|error| format!("创建 HTTP 客户端失败: {error}"))?;
        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            token: token.into(),
            session_id: session_id.into(),
            client,
            next_key: AtomicU64::new(1),
        })
    }

    fn act_request(&self, step: &PlaybookStep, dry_run: bool) -> Result<ActRequest, String> {
        let template = &step.action;
        let target = parse_target(&template.target)?;
        let params = &template.params;
        let kind = match template.action_kind.as_str() {
            "click" => ActionKind::Click(Click {
                target,
                button: params.get("button").cloned().unwrap_or_else(|| "left".into()),
                count: params.get("count").and_then(|value| value.parse().ok()).unwrap_or(1),
                modifiers: params
                    .get("modifiers")
                    .map(|value| {
                        value
                            .split(',')
                            .map(str::trim)
                            .filter(|part| !part.is_empty())
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
            }),
            "type_text" => ActionKind::TypeText(TypeText {
                target,
                text: params.get("text").cloned().unwrap_or_default(),
                clear_first: params.get("clear_first").is_some_and(|value| value == "true" || value == "1"),
            }),
            "key_combo" => ActionKind::KeyCombo(KeyCombo {
                keys: required(params, "keys")?
                    .split(',')
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect(),
            }),
            "scroll" => ActionKind::Scroll(Scroll {
                target,
                direction: params.get("direction").cloned().unwrap_or_else(|| "down".into()),
                amount: params.get("amount").and_then(|value| value.parse().ok()).unwrap_or(-120),
            }),
            "drag" => ActionKind::Drag(Drag {
                from: Some(parse_point(required(params, "from")?)?),
                to: Some(parse_point(required(params, "to")?)?),
                button: params.get("button").cloned().unwrap_or_else(|| "left".into()),
            }),
            "focus_window" => {
                ActionKind::FocusWindow(FocusWindow { window_id: required(params, "window_id")?.to_owned() })
            }
            "launch_app" => ActionKind::LaunchApp(LaunchApp {
                app_id: required(params, "app_id")?.to_owned(),
                args: params
                    .get("args")
                    .map(|value| {
                        value
                            .split(',')
                            .map(str::trim)
                            .filter(|part| !part.is_empty())
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
            }),
            "wait_for" => {
                let condition = if let Some(text) = params.get("text") {
                    WaitKind::TextAppears(TextCondition { text: text.clone() })
                } else if let Some(query_target) = target.clone() {
                    let query = match query_target.locator {
                        Some(Locator::Query(query)) => query,
                        _ => return Err("wait_for 目标必须是语义查询".into()),
                    };
                    WaitKind::ElementAppears(query)
                } else {
                    return Err("wait_for 需要 text 参数或目标选择器".into());
                };
                ActionKind::WaitFor(WaitFor {
                    condition: Some(WaitCondition { kind: Some(condition) }),
                    timeout_ms: params.get("timeout_ms").and_then(|value| value.parse().ok()).unwrap_or(5000),
                })
            }
            "clipboard_set" => {
                ActionKind::ClipboardSet(ClipboardSet { text: required(params, "text")?.to_owned() })
            }
            "clipboard_get" => ActionKind::ClipboardGet(ClipboardGet {}),
            "file_transfer" => ActionKind::FileTransfer(FileTransfer {
                direction: required(params, "direction")?.to_owned(),
                local_path: required(params, "local_path")?.to_owned(),
                remote_path: params.get("remote_path").cloned().unwrap_or_default(),
                file_id: params.get("file_id").cloned().unwrap_or_default(),
                size: params.get("size").and_then(|value| value.parse().ok()).unwrap_or(0),
            }),
            "run_command" => ActionKind::RunCommand(RunCommand {
                argv: required(params, "argv")?.split('\u{1f}').map(str::to_owned).collect(),
                cwd: params.get("cwd").cloned().unwrap_or_default(),
                timeout_ms: params.get("timeout_ms").and_then(|value| value.parse().ok()).unwrap_or(10_000),
            }),
            "set_value" => {
                ActionKind::SetValue(SetValue { target, value: required(params, "value")?.to_owned() })
            }
            "invoke" => ActionKind::Invoke(Invoke { target }),
            other => return Err(format!("Playbook 执行器不支持 action_kind={other}")),
        };
        let key = self.next_key.fetch_add(1, Ordering::SeqCst);
        Ok(ActRequest {
            session_id: self.session_id.clone(),
            task_id: format!("playbook-{}", self.session_id),
            step: key as u32,
            idempotency_key: format!("playbook-{}-{key}", self.session_id),
            action: Some(Action { kind: Some(kind) }),
            precondition: None,
            expect: None,
            intent: step.description.clone(),
            timeout_ms: step.expect.as_ref().map(|expect| expect.timeout_ms.max(1000)).unwrap_or(5000),
            dry_run,
        })
    }

    fn send_act(&self, step: &PlaybookStep, dry_run: bool) -> Result<(), String> {
        let request = self.act_request(step, dry_run)?;
        let body = message_to_json("tz.action.v1.ActRequest", &request)
            .map_err(|error| format!("序列化 ActRequest 失败: {error}"))?;
        let response = self
            .client
            .post(format!("{}/v1/act", self.base_url))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .map_err(|error| format!("网关请求失败: {error}"))?;
        if !response.status().is_success() {
            return Err(format!("网关返回 HTTP {}", response.status()));
        }
        let text = response.text().map_err(|error| format!("读取网关响应失败: {error}"))?;
        let body: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| format!("网关响应不是 JSON: {error}"))?;
        let parsed: ActResponse = json_to_message("tz.gateway.v1.ActResponse", body)
            .map_err(|error| format!("解析 ActResponse 失败: {error}"))?;
        let result = parsed.result.ok_or_else(|| "网关响应缺少 result".to_string())?;
        let status = ActStatus::try_from(result.status).unwrap_or(ActStatus::Error);
        if status != ActStatus::Ok {
            return Err(format!("动作未成功（{status:?}）: {}", result.message));
        }
        Ok(())
    }

    fn observe_text(&self) -> Result<String, String> {
        let request = ObserveRequest { session_id: self.session_id.clone(), ..Default::default() };
        let body =
            message_to_json("tz.action.v1.ObserveRequest", &request).map_err(|error| error.to_string())?;
        let response = self
            .client
            .post(format!("{}/v1/observe", self.base_url))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .map_err(|error| format!("观测请求失败: {error}"))?;
        if !response.status().is_success() {
            return Err(format!("观测返回 HTTP {}", response.status()));
        }
        let text = response.text().map_err(|error| error.to_string())?;
        let body: serde_json::Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        let parsed: ObserveResponse =
            json_to_message("tz.gateway.v1.ObserveResponse", body).map_err(|error| error.to_string())?;
        let observation = parsed.observation.ok_or_else(|| "观测响应缺少 observation".to_string())?;
        let mut text = observation.compact_text;
        for element in observation.elements {
            if !element.name.is_empty() {
                text.push('\n');
                text.push_str(&element.name);
            }
        }
        Ok(text)
    }
}

impl StepExecutor for GatewayStepExecutor {
    fn dry_run(&mut self, step: &PlaybookStep) -> Result<(), String> {
        self.send_act(step, true)
    }
    fn execute(&mut self, step: &PlaybookStep) -> Result<(), String> {
        self.send_act(step, false)
    }
    fn rollback(&mut self, step: &PlaybookStep) -> Result<(), String> {
        self.send_act(step, false)
    }
    fn check_success(&mut self, check: &str) -> bool {
        self.observe_text().is_ok_and(|text| text.contains(check))
    }
}

fn required<'a>(params: &'a HashMap<String, String>, key: &str) -> Result<&'a str, String> {
    params
        .get(key)
        .map(String::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("缺少参数 {key}"))
}

fn parse_point(value: &str) -> Result<Point, String> {
    let mut parts = value.split(',');
    let x = parts
        .next()
        .and_then(|part| part.trim().parse::<f64>().ok())
        .ok_or_else(|| format!("坐标无效: {value}"))?;
    let y = parts
        .next()
        .and_then(|part| part.trim().parse::<f64>().ok())
        .ok_or_else(|| format!("坐标无效: {value}"))?;
    Ok(Point { x, y })
}

fn parse_target(target: &str) -> Result<Option<Target>, String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut role = String::new();
    let mut name = String::new();
    let mut text = String::new();
    let mut window_id = String::new();
    for part in trimmed.split(';') {
        let (key, value) = part.split_once(':').ok_or_else(|| format!("目标选择器格式错误: {part}"))?;
        match key.trim() {
            "role" => role = value.trim().to_owned(),
            "name" => name = value.trim().to_owned(),
            "text" => text = value.trim().to_owned(),
            "window" | "window_id" => window_id = value.trim().to_owned(),
            other => return Err(format!("不支持的目标选择器字段: {other}")),
        }
    }
    Ok(Some(Target {
        snapshot_id: String::new(),
        locator: Some(Locator::Query(ElementQuery { role, name, text, exact: true, window_id })),
    }))
}

impl GatewayStepExecutor {
    /// 供测试/诊断使用：不访问网络时可直接校验目标选择器解析是否有明显错误。
    pub fn validate_step(step: &PlaybookStep) -> Result<(), String> {
        if step.action.action_kind.trim().is_empty() {
            return Err("action_kind 为空".into());
        }
        let _ = parse_target(&step.action.target)?;
        if let Some(expect) = &step.expect {
            if expect.condition.trim().is_empty() {
                return Err("expect.condition 为空".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ExpectTemplate, PlaybookStep};

    #[test]
    fn selector_and_target_validation() {
        let step = PlaybookStep {
            description: "点击确定".into(),
            action: crate::ActionTemplate {
                action_kind: "click".into(),
                params: HashMap::new(),
                target: "role:button;name:确定".into(),
            },
            expect: Some(ExpectTemplate { condition: "text_visible".into(), timeout_ms: 1000 }),
        };
        GatewayStepExecutor::validate_step(&step).expect("校验失败");
        match parse_target("role:button;name:确定").expect("解析失败").and_then(|target| target.locator)
        {
            Some(Locator::Query(query)) => {
                assert_eq!(query.role, "button");
                assert_eq!(query.name, "确定");
            }
            _ => panic!("关键选择器未解析为语义查询"),
        }
    }
}
