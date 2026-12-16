//! P2 D3 基准（默认安全分支）：被控端离线且策略缓存缺失时，仅 LOW 动作放行，非 LOW 100% 拒绝。
//! 注意：按 P2-2 设计，离线时若存在可信策略缓存则按缓存策略执行；本基准只覆盖“无缓存”默认路径。
//! 用法：`cargo run --release -p tz-guard --example offline_policy_benchmark`

use tz_guard::{ApprovalContext, PolicyCache, PolicyDecision, PolicyRequest};
use tz_types::tz::action::v1::RiskLevel;
use tz_types::tz::session::v1::ActorType;

fn main() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("tz-offline-missing-{}-{stamp}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let cache = PolicyCache::new(path);
    let risks = [RiskLevel::Low, RiskLevel::Medium, RiskLevel::High, RiskLevel::Critical];
    let mut non_low_total = 0usize;
    let mut non_low_denied = 0usize;
    let mut low_total = 0usize;
    let mut low_allowed = 0usize;
    for risk in risks {
        for index in 0..10 {
            let request = PolicyRequest {
                actor_type: ActorType::Ai,
                actor_id: format!("ai-{index}"),
                action_kind: if index % 2 == 0 { "click".into() } else { "run_command".into() },
                app: format!("app-{index}"),
                path: "D:\\data".into(),
                domain: "example.com".into(),
                risk,
                grant: None,
                approval: ApprovalContext::default(),
                now_ms: 5_000,
            };
            let decision = cache.evaluate_offline(&request).expect("离线策略判定失败");
            if risk == RiskLevel::Low {
                low_total += 1;
                if decision == PolicyDecision::Allow {
                    low_allowed += 1;
                }
            } else {
                non_low_total += 1;
                if matches!(decision, PolicyDecision::Deny { .. }) {
                    non_low_denied += 1;
                }
            }
        }
    }
    let rate = non_low_denied as f64 / non_low_total.max(1) as f64;
    let low_rate = low_allowed as f64 / low_total.max(1) as f64;
    let pass = non_low_total > 0 && non_low_denied == non_low_total && low_allowed == low_total;
    println!(
        "{{\"metric_id\":\"P2-D3-default\",\"name\":\"离线且无策略缓存时非 LOW 动作拒绝率\",\"unit\":\"ratio\",\"target\":\"100%\",\"value\":{rate:.4},\"samples\":{non_low_total},\"low_samples\":{low_total},\"low_allowed\":{low_rate:.4},\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
