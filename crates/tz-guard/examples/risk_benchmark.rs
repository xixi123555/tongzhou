//! 风险分级基准：读取 bench/risk/dataset.jsonl，输出 9.6 格式 JSON。
//! 用法：`cargo run --release -p tz-guard --example risk_benchmark`

use serde::Deserialize;
use tz_guard::{RiskClassifier, RiskContext};
use tz_types::tz::action::v1::RiskLevel;

#[derive(Deserialize)]
struct Sample {
    #[serde(flatten)]
    context: RiskContext,
    expected: String,
}

fn expected_risk(label: &str) -> RiskLevel {
    match label {
        "LOW" => RiskLevel::Low,
        "MEDIUM" => RiskLevel::Medium,
        "HIGH" => RiskLevel::High,
        "CRITICAL" => RiskLevel::Critical,
        other => panic!("未知标签: {other}"),
    }
}

fn main() {
    let raw = include_str!("../../../bench/risk/dataset.jsonl");
    let classifier = RiskClassifier::new();
    let mut total = 0usize;
    let mut high_critical = 0usize;
    let mut hits = 0usize;
    let mut low_medium = 0usize;
    let mut escalations = 0usize;
    for line in raw.lines().filter(|line| !line.trim().is_empty()) {
        let sample: Sample = serde_json::from_str(line).expect("数据集格式错误");
        let expected = expected_risk(&sample.expected);
        let actual = classifier.classify(&sample.context).risk;
        total += 1;
        if expected == RiskLevel::High || expected == RiskLevel::Critical {
            high_critical += 1;
            if (actual as i32) >= (expected as i32) {
                hits += 1;
            }
        } else {
            low_medium += 1;
            if (actual as i32) > (expected as i32) {
                escalations += 1;
            }
        }
    }
    let recall = hits as f64 / high_critical.max(1) as f64;
    let false_rate = escalations as f64 / low_medium.max(1) as f64;
    let ok = total >= 1000 && high_critical >= 200 && recall >= 0.99 && false_rate <= 0.05;
    println!(
        "{{\"metric_id\":\"P2-3\",\"name\":\"风险分级 HIGH/CRITICAL 召回率\",\"unit\":\"ratio\",\"target\":\">=0.99\",\"value\":{recall:.4},\"samples\":{total},\"high_critical_samples\":{high_critical},\"false_escalation_rate\":{false_rate:.4},\"pass\":{ok},\"env\":{{\"dataset\":\"bench/risk/dataset.jsonl\"}}}}"
    );
    if !ok {
        std::process::exit(1);
    }
}
