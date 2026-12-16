//! 打码基准：在 bench/redaction/dataset.jsonl 上评估区域召回率/精确率，并测量 I420 帧打码延迟。
//! 用法：`cargo run --release -p tz-guard --example redaction_benchmark`

use serde::Deserialize;
use std::time::Instant;
use tz_capture::I420Frame;
use tz_guard::redact::{
    plan_redaction, redact_frame_i420, NormalizedRect, RedactionRegion, RedactionRequest,
};

#[derive(Deserialize)]
struct ExpectedRegion {
    kind: String,
    bounds: NormalizedRect,
}

#[derive(Deserialize)]
struct Sample {
    #[serde(flatten)]
    request: RedactionRequest,
    expected_regions: Vec<ExpectedRegion>,
}

fn iou(a: &NormalizedRect, b: &NormalizedRect) -> f64 {
    let x1 = a.x.max(b.x);
    let y1 = a.y.max(b.y);
    let x2 = (a.x + a.width).min(b.x + b.width);
    let y2 = (a.y + a.height).min(b.y + b.height);
    let inter = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    let union = a.width * a.height + b.width * b.height - inter;
    if union <= 0.0 {
        0.0
    } else {
        inter / union
    }
}

fn matches(expected: &ExpectedRegion, actual: &RedactionRegion) -> bool {
    (actual.reason == expected.kind || actual.reason.starts_with(&format!("{}:", expected.kind)))
        && iou(&actual.bounds, &expected.bounds) >= 0.99
}

fn main() {
    let raw = include_str!("../../../bench/redaction/dataset.jsonl");
    let samples: Vec<Sample> = raw
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("数据集格式错误"))
        .collect();
    let mut total_expected = 0usize;
    let mut matched_expected = 0usize;
    let mut total_actual = 0usize;
    let mut matched_actual = 0usize;
    let mut frame_latencies_ms: Vec<f64> = Vec::new();

    for (index, sample) in samples.iter().enumerate() {
        let plan = plan_redaction(&sample.request);
        total_expected += sample.expected_regions.len();
        for expected in &sample.expected_regions {
            if plan.regions.iter().any(|actual| matches(expected, actual)) {
                matched_expected += 1;
            }
        }
        total_actual += plan.regions.len();
        for actual in &plan.regions {
            if sample.expected_regions.iter().any(|expected| matches(expected, actual)) {
                matched_actual += 1;
            }
        }
        // 为每条标注生成一张 1280x720 合成帧并实际打码，测量额外延迟。
        let width = 1280u32;
        let height = 720u32;
        let mut frame = I420Frame::new(
            width,
            height,
            vec![128u8; (width * height) as usize],
            vec![128u8; ((width / 2) * (height / 2)) as usize],
            vec![128u8; ((width / 2) * (height / 2)) as usize],
            0,
        );
        let started = Instant::now();
        redact_frame_i420(&mut frame, &plan.regions);
        frame_latencies_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        let _ = index;
    }

    frame_latencies_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p95 = frame_latencies_ms[(frame_latencies_ms.len() * 95 / 100).min(frame_latencies_ms.len() - 1)];
    let recall = matched_expected as f64 / total_expected.max(1) as f64;
    let precision = matched_actual as f64 / total_actual.max(1) as f64;
    let recall_ok = samples.len() >= 500 && recall >= 0.98;
    let precision_ok = precision >= 0.90;
    let latency_ok = p95 <= 8.0;
    println!(
        "{{\"metric_id\":\"D4\",\"name\":\"打码敏感区域召回率\",\"unit\":\"ratio\",\"target\":\">=0.98\",\"value\":{recall:.4},\"precision\":{precision:.4},\"samples\":{},\"pass\":{recall_ok}}}",
        samples.len()
    );
    println!(
        "{{\"metric_id\":\"D4-precision\",\"name\":\"打码敏感区域精确率\",\"unit\":\"ratio\",\"target\":\">=0.90\",\"value\":{precision:.4},\"samples\":{},\"pass\":{precision_ok}}}",
        samples.len()
    );
    println!(
        "{{\"metric_id\":\"D4-latency\",\"name\":\"打码额外延迟 p95（1280x720 I420）\",\"unit\":\"ms\",\"target\":\"<=8\",\"value\":{p95:.4},\"samples\":{},\"pass\":{latency_ok}}}",
        frame_latencies_ms.len()
    );
    if !(recall_ok && precision_ok && latency_ok) {
        std::process::exit(1);
    }
}
