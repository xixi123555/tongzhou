//! B3.7 基准：对同一幂等键注入 1000 次网络重试，验证动作只执行一次（无重复输入注入）。
//! 用法：`cargo run --release -p tz-action --example idempotency_benchmark`

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tz_action::{ActionEngine, ActionGuard, ActionPlatform, GuardRequest, GuardVerdict, ObservationProvider};
use tz_input::InputInjector;
use tz_perception::{build_observation, ElementSeed};
use tz_types::tz::action::v1::target::Locator;
use tz_types::tz::action::v1::{
    action, ActRequest, ActStatus, Action, Click, Observation, PerceptionSource, Target,
};
use tz_types::tz::common::v1::{Display, Rect, WindowInfo};
use tz_types::tz::input::v1::InputEvent;

struct StableProvider {
    observation: Observation,
}

impl ObservationProvider for StableProvider {
    fn observe(&mut self) -> anyhow::Result<Observation> {
        Ok(self.observation.clone())
    }
}

struct CountingInjector {
    count: Arc<AtomicUsize>,
}

impl InputInjector for CountingInjector {
    fn inject(&mut self, _event: &InputEvent) -> anyhow::Result<()> {
        self.count.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn release_all(&mut self) {}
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
    fn file_transfer(
        &mut self,
        _direction: &str,
        _local_path: &str,
        _remote_path: &str,
    ) -> anyhow::Result<u64> {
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

struct AllowGuard;

impl ActionGuard for AllowGuard {
    fn check(&mut self, _request: &GuardRequest) -> GuardVerdict {
        GuardVerdict::Allow { risk: tz_types::tz::action::v1::RiskLevel::Low, reasons: vec![] }
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, width: w, height: h }
}

fn main() {
    let observation = build_observation(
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
            title: "幂等测试".into(),
            app_id: "app.exe".into(),
            process_name: "app.exe".into(),
            focused: true,
            bounds: Some(rect(0.0, 0.0, 1.0, 1.0)),
            display_id: "d1".into(),
        }],
        "w1".into(),
        PerceptionSource::A11y,
        vec![ElementSeed::new("button", "确定", rect(0.1, 0.1, 0.2, 0.1), "w1").with_state("enabled")],
        300,
        1_000,
    );
    let snapshot_id = observation.snapshot_id.clone();
    let count = Arc::new(AtomicUsize::new(0));
    let mut engine = ActionEngine::new(
        Box::new(StableProvider { observation }),
        Box::new(CountingInjector { count: count.clone() }),
        Box::new(NoopPlatform),
        Box::new(AllowGuard),
    );
    let mut request = ActRequest {
        session_id: "s-bench".into(),
        task_id: "t-bench".into(),
        step: 1,
        idempotency_key: "retry-storm".into(),
        action: Some(Action {
            kind: Some(action::Kind::Click(Click {
                target: Some(Target {
                    snapshot_id: snapshot_id.clone(),
                    locator: Some(Locator::ElementRef("e1".into())),
                }),
                button: "left".into(),
                count: 1,
                modifiers: vec![],
            })),
        }),
        intent: "点击确定".into(),
        ..Default::default()
    };
    let first = engine.act(request.clone());
    let first_count = count.load(Ordering::SeqCst);
    let mut same_audit = true;
    let mut unexpected_ok = 0usize;
    for _ in 0..1000 {
        let retry = engine.act(request.clone());
        if retry.status == ActStatus::Ok as i32 && retry.audit_record_id == first.audit_record_id {
            // 正常：缓存命中返回同一结果
        } else if retry.status == ActStatus::Ok as i32 {
            unexpected_ok += 1;
        }
        if retry.audit_record_id != first.audit_record_id {
            same_audit = false;
        }
    }
    let final_count = count.load(Ordering::SeqCst);
    let extra = final_count.saturating_sub(first_count);
    let duplicate_executions = extra.checked_div(first_count).unwrap_or(extra) + unexpected_ok;
    let duplicates = duplicate_executions;
    let pass = first.status == ActStatus::Ok as i32 && first_count > 0 && duplicates == 0 && same_audit;
    // 让 request 保持被使用，避免编辑器提示；实际 retries 已全部使用。
    request.idempotency_key.push_str("-checked");
    println!(
        "{{\"metric_id\":\"B3.7\",\"name\":\"网络重试导致的重复执行\",\"unit\":\"count\",\"target\":\"0（1000 次重试）\",\"value\":{duplicates},\"samples\":1000,\"first_injections\":{first_count},\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
