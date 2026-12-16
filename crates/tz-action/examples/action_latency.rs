//! 动作引擎延迟测量：从 `act` 下发到输入注入完成（使用计数注入器替代真实系统注入），
//! 输出 9.6 格式 JSON，并校验 p95 ≤ 100ms。
//! 用法：`cargo run --release -p tz-action --example action_latency`

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tz_action::{ActionEngine, ActionGuard, ActionPlatform, GuardRequest, GuardVerdict, ObservationProvider};
use tz_input::InputInjector;
use tz_perception::{build_observation, ElementSeed};
use tz_types::tz::action::v1::action::Kind as ActionKind;
use tz_types::tz::action::v1::target::Locator;
use tz_types::tz::action::v1::{
    ActRequest, ActStatus, Action, Click, Element, Observation, PerceptionSource, RiskLevel, Target,
};
use tz_types::tz::common::v1::{Display, Rect, WindowInfo};
use tz_types::tz::input::v1::InputEvent;

struct ConstantProvider(Observation);
impl ObservationProvider for ConstantProvider {
    fn observe(&mut self) -> anyhow::Result<Observation> {
        Ok(self.0.clone())
    }
}

struct CountingInjector(Arc<AtomicUsize>);
impl InputInjector for CountingInjector {
    fn inject(&mut self, _event: &InputEvent) -> anyhow::Result<()> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn release_all(&mut self) {}
}

struct NeverPlatform;
impl ActionPlatform for NeverPlatform {
    fn focus_window(&mut self, _window_id: &str) -> anyhow::Result<bool> {
        Ok(false)
    }
    fn launch_app(&mut self, _app_id: &str, _args: &[String]) -> anyhow::Result<bool> {
        Ok(false)
    }
    fn run_command(&mut self, _argv: &[String], _cwd: &str, _timeout_ms: u32) -> anyhow::Result<String> {
        anyhow::bail!("benchmark 不执行命令")
    }
    fn clipboard_set(&mut self, _text: &str) -> anyhow::Result<()> {
        anyhow::bail!("未支持")
    }
    fn clipboard_get(&mut self) -> anyhow::Result<String> {
        anyhow::bail!("未支持")
    }
    fn file_transfer(&mut self, _direction: &str, _local: &str, _remote: &str) -> anyhow::Result<u64> {
        anyhow::bail!("未支持")
    }
    fn set_value(&mut self, _element: &Element, _value: &str) -> anyhow::Result<()> {
        anyhow::bail!("未支持")
    }
    fn invoke(&mut self, _element: &Element) -> anyhow::Result<()> {
        anyhow::bail!("未支持")
    }
}

struct AllowGuard;
impl ActionGuard for AllowGuard {
    fn check(&mut self, _request: &GuardRequest) -> GuardVerdict {
        GuardVerdict::Allow { risk: RiskLevel::Low, reasons: vec![] }
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect { x, y, width, height }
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
            title: "设置".into(),
            app_id: "control.exe".into(),
            process_name: "control.exe".into(),
            focused: true,
            bounds: Some(rect(0.0, 0.0, 1.0, 1.0)),
            display_id: "d1".into(),
        }],
        "w1".into(),
        PerceptionSource::A11y,
        vec![ElementSeed::new("button", "确定", rect(0.4, 0.4, 0.2, 0.1), "w1").with_state("enabled")],
        300,
        1,
    );
    let snapshot_id = observation.snapshot_id.clone();
    let injected = Arc::new(AtomicUsize::new(0));
    let mut engine = ActionEngine::new(
        Box::new(ConstantProvider(observation)),
        Box::new(CountingInjector(injected.clone())),
        Box::new(NeverPlatform),
        Box::new(AllowGuard),
    );
    let request = ActRequest {
        session_id: "bench".into(),
        task_id: "action-latency".into(),
        step: 1,
        idempotency_key: String::new(),
        action: Some(Action {
            kind: Some(ActionKind::Click(Click {
                target: Some(Target { snapshot_id, locator: Some(Locator::ElementRef("e1".into())) }),
                button: "left".into(),
                count: 1,
                modifiers: vec![],
            })),
        }),
        precondition: None,
        expect: None,
        intent: "benchmark 点击".into(),
        timeout_ms: 1000,
        dry_run: false,
    };
    for _ in 0..50 {
        let result = engine.act(request.clone());
        assert_eq!(result.status, ActStatus::Ok as i32);
    }
    let samples = 1000usize;
    let mut micros: Vec<u128> = Vec::with_capacity(samples);
    for _ in 0..samples {
        let started = Instant::now();
        let result = engine.act(request.clone());
        micros.push(started.elapsed().as_nanos());
        assert_eq!(result.status, ActStatus::Ok as i32);
    }
    assert_eq!(injected.load(Ordering::SeqCst), (samples + 50) * 3, "每次点击应注入 move/down/up 三个事件");
    micros.sort_unstable();
    let percentile = |ratio: usize| micros[(samples * ratio / 100).min(samples - 1)] as f64 / 1_000_000.0;
    let p50 = percentile(50);
    let p95 = percentile(95);
    let pass = p95 <= 100.0;
    println!(
        "{{\"metric_id\":\"B2.3\",\"name\":\"动作下发到注入完成 p95\",\"unit\":\"ms\",\"target\":\"<=100\",\"value\":{p95:.4},\"p50\":{p50:.4},\"samples\":{samples},\"pass\":{pass},\"env\":{{\"profile\":\"local\",\"host\":\"macOS-arm64\",\"injector\":\"counting\"}}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
