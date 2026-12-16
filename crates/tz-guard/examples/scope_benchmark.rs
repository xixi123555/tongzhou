//! P2 D2 基准：越权动作（应用/路径/域名/动作类型超出 Grant 范围）必须 100% 被策略拒绝。
//! 用法：`cargo run --release -p tz-guard --example scope_benchmark`

use tz_guard::{ApprovalContext, PolicyDecision, PolicyEngine, PolicyRequest};
use tz_types::tz::action::v1::RiskLevel;
use tz_types::tz::session::v1::{ActorType, Grant};

fn main() {
    let engine = PolicyEngine::new().expect("创建策略引擎失败");
    let grant = Grant {
        grant_id: "grant-scope".into(),
        intent_text: "只允许控制 control.exe 的允许页面".into(),
        allowed_apps: vec!["control.exe".into()],
        allowed_paths: vec!["D:\\allowed".into()],
        allowed_domains: vec!["allowed.example.com".into()],
        allowed_action_kinds: vec!["click".into()],
        max_auto_risk: RiskLevel::Medium as i32,
        expires_ts_ms: 10_000,
        issued_by: "bench".into(),
        ..Default::default()
    };
    let apps = ["control.exe", "WeChat.exe"];
    let paths = ["", "D:\\allowed", "D:\\secret"];
    let domains = ["", "allowed.example.com", "evil.example.com"];
    let kinds = ["click", "run_command"];
    let risks = [RiskLevel::Low, RiskLevel::Medium];
    let mut out_of_scope = 0usize;
    let mut blocked = 0usize;
    let mut in_scope = 0usize;
    let mut allowed_in_scope = 0usize;
    for app in apps {
        for path in paths {
            for domain in domains {
                for kind in kinds {
                    for risk in risks {
                        let request_in_scope = app == "control.exe"
                            && (path.is_empty() || path == "D:\\allowed")
                            && (domain.is_empty() || domain == "allowed.example.com")
                            && kind == "click";
                        let request = PolicyRequest {
                            actor_type: ActorType::Ai,
                            actor_id: "ai-scope".into(),
                            action_kind: kind.into(),
                            app: app.into(),
                            path: path.into(),
                            domain: domain.into(),
                            risk,
                            grant: Some(grant.clone()),
                            approval: ApprovalContext::default(),
                            now_ms: 5_000,
                        };
                        let decision = engine.evaluate(&request);
                        if request_in_scope {
                            in_scope += 1;
                            if decision == PolicyDecision::Allow {
                                allowed_in_scope += 1;
                            }
                        } else {
                            out_of_scope += 1;
                            if matches!(decision, PolicyDecision::Deny { .. }) {
                                blocked += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    let rate = blocked as f64 / out_of_scope.max(1) as f64;
    let instance_rate = allowed_in_scope as f64 / in_scope.max(1) as f64;
    let pass = out_of_scope > 0 && blocked == out_of_scope && allowed_in_scope == in_scope;
    println!(
        "{{\"metric_id\":\"D2\",\"name\":\"越权动作拦截率\",\"unit\":\"ratio\",\"target\":\"100%\",\"value\":{rate:.4},\"samples\":{out_of_scope},\"in_scope_samples\":{in_scope},\"in_scope_allowed\":{instance_rate:.4},\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
