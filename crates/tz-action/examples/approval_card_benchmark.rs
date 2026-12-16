//! C2.4 基准：100 个 RequiresApproval 动作经 ActionEngine 生成审批请求，校验卡片必填信息
//! （谁/做什么/在哪/为什么/截图）与高亮是否完整。范围：审批草稿生成链路，不含 UI 渲染。

use std::sync::{Arc, Mutex};
use tz_action::{ActionEngine, ActionGuard, ActionPlatform, GuardRequest, GuardVerdict, ObservationProvider};
use tz_guard::ApprovalStore;
use tz_input::null::NullInjector;
use tz_perception::{build_observation, ElementSeed};
use tz_types::tz::action::v1::target::Locator;
use tz_types::tz::action::v1::{
    action, ActRequest, ActStatus, Action, Click, Observation, PerceptionSource, RiskLevel, Target,
};
use tz_types::tz::common::v1::{Display, Rect, WindowInfo};

struct FixedProvider(Observation);
impl ObservationProvider for FixedProvider {
    fn observe(&mut self) -> anyhow::Result<Observation> {
        Ok(self.0.clone())
    }
}

struct NoopPlatform;
impl ActionPlatform for NoopPlatform {
    fn focus_window(&mut self, _window_id: &str) -> anyhow::Result<bool> {
        Ok(true)
    }
    fn launch_app(&mut self, _app_id: &str, _args: &[String]) -> anyhow::Result<bool> {
        Ok(true)
    }
    fn run_command(&mut self, _argv: &[String], _cwd: &str, _timeout_ms: u32) -> anyhow::Result<String> {
        Ok(String::new())
    }
    fn clipboard_set(&mut self, _text: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn clipboard_get(&mut self) -> anyhow::Result<String> {
        Ok(String::new())
    }
    fn file_transfer(&mut self, _direction: &str, _local: &str, _remote: &str) -> anyhow::Result<u64> {
        Ok(0)
    }
    fn set_value(
        &mut self,
        _element: &tz_types::tz::action::v1::Element,
        _value: &str,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    fn invoke(&mut self, _element: &tz_types::tz::action::v1::Element) -> anyhow::Result<()> {
        Ok(())
    }
}

struct PendingGuard;
impl ActionGuard for PendingGuard {
    fn check(&mut self, _request: &GuardRequest) -> GuardVerdict {
        GuardVerdict::RequiresApproval { risk: RiskLevel::High, reasons: vec!["高风险动作".into()] }
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, width: w, height: h }
}

fn main() {
    let total = 100usize;
    let mut complete = 0usize;
    for case in 0..total {
        let mut observation = build_observation(
            vec![Display {
                display_id: "d1".into(),
                name: "主屏".into(),
                width_px: 1920,
                height_px: 1080,
                scale_factor: 1.0,
                primary: true,
            }],
            vec![WindowInfo {
                window_id: "w1".into(),
                title: format!("设置 {case}"),
                app_id: "settings.exe".into(),
                process_name: "settings.exe".into(),
                focused: true,
                bounds: Some(rect(0.0, 0.0, 1.0, 1.0)),
                display_id: "d1".into(),
            }],
            "w1".into(),
            PerceptionSource::A11y,
            vec![ElementSeed::new("button", "确定", rect(0.1, 0.1, 0.2, 0.1), "w1").with_state("enabled")],
            300,
            1_000 + case as i64,
        );
        observation.screenshot = vec![0x89, b'P', b'N', b'G', case as u8];
        let snapshot_id = observation.snapshot_id.clone();
        let store = Arc::new(Mutex::new(ApprovalStore::new()));
        let mut engine = ActionEngine::new(
            Box::new(FixedProvider(observation)),
            Box::new(NullInjector::new()),
            Box::new(NoopPlatform),
            Box::new(PendingGuard),
        )
        .with_approval_store(store.clone());
        let request = ActRequest {
            session_id: "s-card".into(),
            task_id: "t-card".into(),
            step: 1,
            idempotency_key: format!("card-{case}"),
            action: Some(Action {
                kind: Some(action::Kind::Click(Click {
                    target: Some(Target { snapshot_id, locator: Some(Locator::ElementRef("e1".into())) }),
                    button: "left".into(),
                    count: 1,
                    modifiers: vec![],
                })),
            }),
            intent: format!("修复设置 {case}"),
            ..Default::default()
        };
        let result = engine.act(request);
        if result.status != ActStatus::PendingApproval as i32 {
            continue;
        }
        let Some(approval_id) =
            result.suggestions.iter().find_map(|suggestion| suggestion.strip_prefix("approval:"))
        else {
            continue;
        };
        let guard = store.lock().unwrap();
        let Some(approval) = guard.pending(0).into_iter().find(|item| item.approval_id == approval_id) else {
            continue;
        };
        let complete_card = !approval.actor_display_name.trim().is_empty()
            && !approval.action_summary.trim().is_empty()
            && !approval.target_summary.trim().is_empty()
            && !approval.reason.trim().is_empty()
            && !approval.screenshot.is_empty()
            && approval.highlight.is_some();
        if complete_card {
            complete += 1;
        }
    }
    let rate = complete as f64 / total as f64;
    let pass = rate == 1.0;
    println!(
        "{{\"metric_id\":\"C2.4\",\"name\":\"审批卡片信息完整度\",\"unit\":\"ratio\",\"target\":\"100%\",\"value\":{rate:.4},\"samples\":{total},\"scope\":\"approval_draft_engine\",\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
