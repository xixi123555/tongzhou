//! 语义流带宽与镜像一致性基准（P8-1）：
//! 在文档编辑、设置页、文件管理器三个合成办公场景上连续 60 秒（120 帧、500ms 间隔）
//! 编码 UI 树增量，校验接收端镜像树与真实观测 100% 一致，并计算平均带宽。
//! 用法：`cargo run --release -p tz-semantic --example semantic_bandwidth`

use tz_perception::{build_observation, ElementSeed};
use tz_semantic::{decode_frame, FrameKind, MirrorTree, SemanticEncoder};
use tz_types::tz::action::v1::{Observation, PerceptionSource};
use tz_types::tz::common::v1::{Display, Rect, WindowInfo};

const FRAMES: usize = 120;
const INTERVAL_MS: i64 = 500;
const TOTAL_MS: f64 = 60_000.0;

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, width: w, height: h }
}

fn window(title: &str) -> WindowInfo {
    WindowInfo {
        window_id: "w1".into(),
        title: title.into(),
        app_id: "office".into(),
        process_name: "office".into(),
        focused: true,
        bounds: Some(rect(0.0, 0.0, 1.0, 1.0)),
        display_id: "d1".into(),
    }
}

fn display() -> Display {
    Display {
        display_id: "d1".into(),
        name: "主屏".into(),
        width_px: 1920,
        height_px: 1080,
        scale_factor: 1.0,
        primary: true,
    }
}

fn observation(step: usize, scenario: &str) -> Observation {
    let seeds = match scenario {
        "doc" => vec![
            ElementSeed::new("button", "保存", rect(0.1, 0.05, 0.08, 0.04), "w1").with_state("enabled"),
            ElementSeed::new("button", "撤销", rect(0.2, 0.05, 0.08, 0.04), "w1").with_state("enabled"),
            ElementSeed::new("textbox", "文档正文", rect(0.1, 0.15, 0.8, 0.7), "w1").with_value(&format!(
                "第 {step} 段：remoteFuture 文档编辑测试内容，用于模拟逐字输入与段落更新"
            )),
            ElementSeed::new("status", "字数", rect(0.1, 0.9, 0.2, 0.03), "w1")
                .with_value(&format!("{} 字", step * 17 + 42)),
        ],
        "settings" => vec![
            ElementSeed::new("listitem", "系统", rect(0.05, 0.1, 0.15, 0.04), "w1")
                .with_state(if step.is_multiple_of(3) { "selected" } else { "enabled" }),
            ElementSeed::new("listitem", "网络和 Internet", rect(0.05, 0.16, 0.15, 0.04), "w1")
                .with_state(if step % 3 == 1 { "selected" } else { "enabled" }),
            ElementSeed::new("checkbox", "WLAN", rect(0.3, 0.2, 0.2, 0.04), "w1")
                .with_state("enabled")
                .with_state(if step.is_multiple_of(2) { "checked" } else { "unchecked" }),
            ElementSeed::new("checkbox", "蓝牙", rect(0.3, 0.28, 0.2, 0.04), "w1")
                .with_state("enabled")
                .with_state(if step.is_multiple_of(5) { "checked" } else { "unchecked" }),
            ElementSeed::new("button", "保存", rect(0.7, 0.85, 0.1, 0.04), "w1").with_state("enabled"),
        ],
        "files" => {
            let mut items = vec![
                ElementSeed::new("textbox", "地址栏", rect(0.1, 0.05, 0.6, 0.04), "w1")
                    .with_value("C:\\Users\\test\\Documents"),
                ElementSeed::new("button", "上一级", rect(0.75, 0.05, 0.08, 0.04), "w1"),
            ];
            for index in 0..5 {
                let name = if index == 0 && step.is_multiple_of(10) {
                    format!("新建文档-{step}.txt")
                } else {
                    format!("文件-{index}.txt")
                };
                let mut item = ElementSeed::new(
                    "listitem",
                    &name,
                    rect(0.1, 0.15 + index as f64 * 0.08, 0.6, 0.06),
                    "w1",
                );
                if index == step % 5 {
                    item = item.with_state("selected");
                }
                items.push(item);
            }
            items
        }
        _ => Vec::new(),
    };
    let mut observation = build_observation(
        vec![display()],
        vec![window(match scenario {
            "doc" => "LibreOffice Writer",
            "settings" => "设置",
            _ => "文件资源管理器",
        })],
        "w1".into(),
        PerceptionSource::A11y,
        seeds,
        300,
        step as i64 * INTERVAL_MS,
    );
    observation.screenshot = vec![0u8; 4096];
    observation.screenshot_sha256 = "screenshot-hash-placeholder".into();
    observation
}

fn main() {
    let mut total_bytes = 0u64;
    let mut total_frames = 0usize;
    let mut consistency_failures = 0usize;
    for scenario in ["doc", "settings", "files"] {
        let mut encoder = SemanticEncoder::new(format!("bench-{scenario}"));
        let mut receiver = MirrorTree::new();
        let mut scenario_bytes = 0u64;
        for step in 0..FRAMES {
            let observation = observation(step, scenario);
            let encoded = encoder.encode(&observation).expect("语义帧编码失败");
            assert_eq!(
                encoded.kind,
                if step == 0 { FrameKind::Snapshot } else { FrameKind::Delta },
                "首帧必须是快照，后续应为增量"
            );
            let decoded = decode_frame(&encoded.bytes).expect("语义帧解码失败");
            receiver.apply_frame(&decoded).expect("接收端应用语义帧失败");
            if !receiver.matches(&observation) {
                consistency_failures += 1;
            }
            scenario_bytes += encoded.bytes.len() as u64;
            total_frames += 1;
        }
        total_bytes += scenario_bytes;
        let kbps = scenario_bytes as f64 * 8.0 / TOTAL_MS;
        eprintln!("场景 {scenario}: {scenario_bytes} 字节 / 60s = {kbps:.2} kbps");
    }
    let average_kbps = total_bytes as f64 * 8.0 / TOTAL_MS / 3.0;
    let consistency = 1.0 - consistency_failures as f64 / total_frames.max(1) as f64;
    let pass = average_kbps <= 50.0 && consistency_failures == 0 && total_frames == FRAMES * 3;
    println!(
        "{{\"metric_id\":\"P8-1-bandwidth\",\"name\":\"SEMANTIC 模式办公场景平均带宽（合成场景）\",\"unit\":\"kbps\",\"target\":\"<=50\",\"value\":{average_kbps:.4},\"samples\":{total_frames},\"scenarios\":3,\"pass\":{pass}}}"
    );
    println!(
        "{{\"metric_id\":\"P8-1\",\"name\":\"镜像树一致性抽检通过率\",\"unit\":\"ratio\",\"target\":\"100%\",\"value\":{consistency:.4},\"samples\":{total_frames},\"pass\":{}}}",
        consistency_failures == 0
    );
    if !pass {
        std::process::exit(1);
    }
}
