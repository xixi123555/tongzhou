//! 策略判定延迟测量：输出 9.6 格式 JSON，并校验 p99 ≤ 1ms。
//! 用法：`cargo run --release -p tz-guard --example policy_latency`

use std::hint::black_box;
use std::time::Instant;
use tz_guard::{ApprovalContext, PolicyEngine, PolicyRequest};
use tz_types::tz::action::v1::RiskLevel;
use tz_types::tz::session::v1::{ActorType, Grant};

fn main() {
    let engine = PolicyEngine::new().expect("加载策略失败");
    let grant = Grant {
        grant_id: "bench".into(),
        intent_text: "benchmark".into(),
        allowed_apps: vec!["control.exe".into()],
        allowed_paths: vec![],
        allowed_domains: vec![],
        allowed_action_kinds: vec!["click".into()],
        max_auto_risk: RiskLevel::Medium as i32,
        redaction: 2,
        expires_ts_ms: i64::MAX,
        allow_file_transfer: false,
        issued_by: "bench".into(),
    };
    let request = PolicyRequest {
        actor_type: ActorType::Ai,
        actor_id: "ai-bench".into(),
        action_kind: "click".into(),
        app: "control.exe".into(),
        path: String::new(),
        domain: String::new(),
        risk: RiskLevel::Low,
        grant: Some(grant),
        approval: ApprovalContext::default(),
        now_ms: 1_000,
    };
    for _ in 0..200 {
        black_box(engine.evaluate(&request));
    }
    let samples = 2000usize;
    let mut micros: Vec<u128> = Vec::with_capacity(samples);
    for _ in 0..samples {
        let started = Instant::now();
        black_box(engine.evaluate(&request));
        micros.push(started.elapsed().as_nanos());
    }
    micros.sort_unstable();
    let p50 = micros[samples / 2] as f64 / 1_000_000.0;
    let p95 = micros[samples * 95 / 100] as f64 / 1_000_000.0;
    let p99 = micros[samples * 99 / 100] as f64 / 1_000_000.0;
    let pass = p99 <= 1.0;
    println!(
        "{{\"metric_id\":\"P2-2\",\"name\":\"单次策略判定 p99\",\"unit\":\"ms\",\"target\":\"<=1\",\"value\":{p99:.4},\"p50\":{p50:.4},\"p95\":{p95:.4},\"samples\":{samples},\"pass\":{pass},\"env\":{{\"profile\":\"local\",\"host\":\"macOS-arm64\"}}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
