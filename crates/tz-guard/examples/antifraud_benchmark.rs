//! 反诈基准（P6-3 / D5、D6）：在 bench/antifraud/dataset.jsonl 上评估诈骗检出率与正常会话误报率。
//! 用法：`cargo run --release -p tz-guard --example antifraud_benchmark`

use tz_guard::{evaluate_antifraud, AntiFraudContext};

fn main() {
    let raw = include_str!("../../../bench/antifraud/dataset.jsonl");
    let mut scam_total = 0usize;
    let mut scam_hits = 0usize;
    let mut normal_total = 0usize;
    let mut false_positives = 0usize;
    for line in raw.lines().filter(|line| !line.trim().is_empty()) {
        let sample: serde_json::Value = serde_json::from_str(line).expect("数据集格式错误");
        let expected = sample.get("expected").and_then(|value| value.as_str()).unwrap_or_default().to_owned();
        let context: AntiFraudContext = serde_json::from_value(sample).expect("解析反诈上下文失败");
        let assessment = evaluate_antifraud(&context);
        match expected.as_str() {
            "scam" => {
                scam_total += 1;
                if assessment.is_alert() {
                    scam_hits += 1;
                }
            }
            "normal" => {
                normal_total += 1;
                if assessment.is_alert() {
                    false_positives += 1;
                }
            }
            other => panic!("未知标签: {other}"),
        }
    }
    let detection = scam_hits as f64 / scam_total.max(1) as f64;
    let false_positive = false_positives as f64 / normal_total.max(1) as f64;
    let detection_ok = scam_total >= 50 && detection >= 0.95;
    let false_ok = normal_total >= 500 && false_positive <= 0.02;
    println!(
        "{{\"metric_id\":\"D5\",\"name\":\"反诈检出率\",\"unit\":\"ratio\",\"target\":\">=0.95\",\"value\":{detection:.4},\"samples\":{scam_total},\"pass\":{detection_ok}}}"
    );
    println!(
        "{{\"metric_id\":\"D6\",\"name\":\"反诈误报率\",\"unit\":\"ratio\",\"target\":\"<=0.02\",\"value\":{false_positive:.4},\"samples\":{normal_total},\"pass\":{false_ok}}}"
    );
    if !(detection_ok && false_ok) {
        std::process::exit(1);
    }
}
