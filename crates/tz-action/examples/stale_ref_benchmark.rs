//! B3.8 基准：100 个界面变化场景，验证 STALE_REF 的 suggestions 第一项指向变化后的正确元素。
//! 用法：`cargo run --release -p tz-action --example stale_ref_benchmark`

use std::collections::VecDeque;
use tz_action::{ActionEngine, ActionGuard, ActionPlatform, GuardRequest, GuardVerdict, ObservationProvider};
use tz_input::null::NullInjector;
use tz_perception::{build_observation, ElementSeed};
use tz_types::tz::action::v1::target::Locator;
use tz_types::tz::action::v1::{
    action, ActRequest, ActStatus, Action, Click, Observation, PerceptionSource, RiskLevel, Target,
};
use tz_types::tz::common::v1::{Display, Rect, WindowInfo};

struct ScriptedProvider {
    observations: VecDeque<Observation>,
    last: Observation,
}

impl ObservationProvider for ScriptedProvider {
    fn observe(&mut self) -> anyhow::Result<Observation> {
        if let Some(observation) = self.observations.pop_front() {
            self.last = observation.clone();
            Ok(observation)
        } else {
            Ok(self.last.clone())
        }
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
        GuardVerdict::Allow { risk: RiskLevel::Low, reasons: vec![] }
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, width: w, height: h }
}

fn observation(index: usize, target_name: &str, include_new_first: bool) -> Observation {
    let mut seeds = Vec::new();
    if include_new_first {
        let new_name = format!("新增按钮-{index}");
        seeds.push(ElementSeed::new("button", &new_name, rect(0.05, 0.7, 0.1, 0.05), "w1"));
    }
    // 目标按钮的位置每次略变，名字唯一；界面变化后的新 ref 会因新增按钮而后移。
    let x = 0.1 + (index % 7) as f64 * 0.05;
    seeds.push(
        ElementSeed::new("button", target_name, rect(x, 0.2 + (index % 3) as f64 * 0.05, 0.2, 0.08), "w1")
            .with_state("enabled"),
    );
    let decoy_name = format!("干扰按钮-{index}");
    seeds.push(ElementSeed::new("button", &decoy_name, rect(0.5, 0.5, 0.15, 0.06), "w1"));
    build_observation(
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
            title: "B3.8 基准".into(),
            app_id: "app".into(),
            process_name: "app".into(),
            focused: true,
            bounds: Some(rect(0.0, 0.0, 1.0, 1.0)),
            display_id: "d1".into(),
        }],
        "w1".into(),
        PerceptionSource::A11y,
        seeds,
        300,
        1_000 + index as i64,
    )
}

fn main() {
    let mut hits = 0usize;
    let mut total = 0usize;
    let mut first_missing = 0usize;
    for index in 0..100 {
        total += 1;
        let target_name = format!("目标按钮-{index}");
        let initial = observation(index, &target_name, false);
        let changed = observation(index, &target_name, true);
        let old_ref = initial
            .elements
            .iter()
            .find(|element| element.name == target_name)
            .map(|element| element.r#ref.clone())
            .expect("初始观测缺少目标");
        let expected = changed
            .elements
            .iter()
            .find(|element| element.role == "button" && element.name == target_name)
            .map(|element| element.r#ref.clone())
            .expect("变化后观测缺少目标");
        let mut engine = ActionEngine::new(
            Box::new(ScriptedProvider {
                observations: VecDeque::from(vec![initial.clone(), changed]),
                last: initial.clone(),
            }),
            Box::new(NullInjector::new()),
            Box::new(NoopPlatform),
            Box::new(AllowGuard),
        );
        engine.observe().expect("首次观测失败");
        let request = ActRequest {
            session_id: "s-b38".into(),
            task_id: "t-b38".into(),
            step: 1,
            action: Some(Action {
                kind: Some(action::Kind::Click(Click {
                    target: Some(Target {
                        snapshot_id: initial.snapshot_id.clone(),
                        locator: Some(Locator::ElementRef(old_ref)),
                    }),
                    button: "left".into(),
                    count: 1,
                    modifiers: vec![],
                })),
            }),
            intent: "点击目标按钮".into(),
            ..Default::default()
        };
        let result = engine.act(request);
        if result.status != ActStatus::StaleRef as i32 {
            continue;
        }
        match result.suggestions.first() {
            Some(suggestion) if suggestion == &expected => hits += 1,
            _ => first_missing += 1,
        }
    }
    let rate = hits as f64 / total.max(1) as f64;
    let pass = total >= 100 && rate >= 0.90;
    println!(
        "{{\"metric_id\":\"B3.8\",\"name\":\"过期引用 suggestions 第一项正确率\",\"unit\":\"ratio\",\"target\":\">=0.90\",\"value\":{rate:.4},\"samples\":{total},\"misses\":{first_missing},\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
