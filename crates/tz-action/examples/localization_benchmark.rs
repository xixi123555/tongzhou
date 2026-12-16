//! B3.3 基准：在构造的无障碍风格观测树（每棵 8 个元素）上用语义查询定位目标，
//! 通过实际点击注入的指针坐标核对是否命中目标中心；共 300 个单步定位样本。
//! 用法：`cargo run --release -p tz-action --example localization_benchmark`

use tz_action::{ActionEngine, ActionGuard, ActionPlatform, GuardRequest, GuardVerdict, ObservationProvider};
use tz_input::null::{EventLog, NullInjector};
use tz_perception::{build_observation, ElementSeed};
use tz_types::tz::action::v1::target::Locator;
use tz_types::tz::action::v1::{
    action, ActRequest, ActStatus, Action, Click, ElementQuery, Observation, PerceptionSource, RiskLevel,
    Target,
};
use tz_types::tz::common::v1::{Display, Rect, WindowInfo};
use tz_types::tz::input::v1::input_event::Kind as InputKind;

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

fn main() {
    let mut hits = 0usize;
    let total = 300usize;
    for case in 0..total {
        let target_name = format!("目标按钮-{case}");
        let mut seeds = Vec::new();
        for index in 0..7 {
            let role = match index % 3 {
                0 => "checkbox",
                1 => "textbox",
                _ => "button",
            };
            let decoy_name = format!("干扰-{case}-{index}");
            seeds.push(ElementSeed::new(
                role,
                &decoy_name,
                rect(0.05 + (index as f64) * 0.11, 0.05 + ((index * 37) % 50) as f64 / 100.0, 0.08, 0.05),
                "w1",
            ));
        }
        let target_role = match case % 3 {
            0 => "button",
            1 => "checkbox",
            _ => "button",
        };
        let xt = 0.1 + ((case % 7) as f64) * 0.12;
        let yt = 0.1 + ((case / 7 % 6) as f64) * 0.12;
        seeds.push(ElementSeed::new(target_role, &target_name, rect(xt, yt, 0.16, 0.08), "w1"));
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
                title: "定位基准".into(),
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
            10_000 + case as i64,
        );
        let target =
            observation.elements.iter().find(|element| element.name == target_name).expect("缺少目标元素");
        let expected = target
            .bounds
            .as_ref()
            .map(|bounds| (bounds.x + bounds.width / 2.0, bounds.y + bounds.height / 2.0));
        let log = EventLog::new();
        let mut engine = ActionEngine::new(
            Box::new(FixedProvider(observation)),
            Box::new(NullInjector::with_log(log.clone())),
            Box::new(NoopPlatform),
            Box::new(AllowGuard),
        );
        let request = ActRequest {
            session_id: "s-b33".into(),
            task_id: "t-b33".into(),
            step: 1,
            action: Some(Action {
                kind: Some(action::Kind::Click(Click {
                    target: Some(Target {
                        snapshot_id: String::new(),
                        locator: Some(Locator::Query(ElementQuery {
                            role: target_role.into(),
                            name: target_name.clone(),
                            exact: true,
                            window_id: "w1".into(),
                            text: String::new(),
                        })),
                    }),
                    button: "left".into(),
                    count: 1,
                    modifiers: vec![],
                })),
            }),
            intent: "点击目标".into(),
            ..Default::default()
        };
        let result = engine.act(request);
        if result.status != ActStatus::Ok as i32 {
            continue;
        }
        let moved = log.snapshot().into_iter().find_map(|event| match event.kind {
            Some(InputKind::PointerMove(point)) => Some((point.x, point.y)),
            _ => None,
        });
        if let (Some((x, y)), Some((ex, ey))) = (moved, expected) {
            if (x - ex).abs() < 0.002 && (y - ey).abs() < 0.002 {
                hits += 1;
            }
        }
    }
    let rate = hits as f64 / total as f64;
    let pass = total >= 300 && rate >= 0.98;
    println!(
        "{{\"metric_id\":\"B3.3\",\"name\":\"单步定位准确率（无障碍风格观测树语义查询）\",\"unit\":\"ratio\",\"target\":\">=0.98\",\"value\":{rate:.4},\"samples\":{total},\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
