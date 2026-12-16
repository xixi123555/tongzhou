//! C1.2 / C1.4 仲裁器规则基准：1000 次 AI 抢占与交还循环，验证抢占后 AI 无动作授权残留、
//! AI 注入事件不改变状态，且交还后首个动作前必须完成重观测。范围仅限仲裁器状态机。

use tz_arbiter::{AiActionBlocked, ArbiterEvent, ControlArbiter, InputSource};
use tz_types::tz::event::v1::ControlState;

fn main() {
    let total = 1000usize;
    let mut residual = 0usize;
    let mut injected_changed_state = 0usize;
    let mut observe_violations = 0usize;
    for index in 0..total {
        let mut arbiter = ControlArbiter::new("session-c1", "ai-c1");
        let ts = 1_000 + index as i64;
        // 人类批准 AI 接管，AI 必须先观测才能动作。
        arbiter
            .step(ArbiterEvent::AiTakeoverRequest { approved: true, actor_id: "human".into() }, ts)
            .expect("批准接管失败");
        arbiter.step(ArbiterEvent::AiObserve, ts + 1).expect("观测失败");
        if arbiter.authorize_ai_action().is_err() {
            residual += 1;
        }
        // 人类输入立即抢占；抢占后 AI 不应再获得任何动作授权。
        arbiter
            .step(
                ArbiterEvent::HumanInput { source: InputSource::ControllerHuman, actor_id: "human".into() },
                ts + 2,
            )
            .expect("人类抢占失败");
        if arbiter.authorize_ai_action().is_ok() {
            residual += 1;
        }
        // AI 注入事件不得重新夺取控制权或改变状态。
        let before = arbiter.state();
        let _ = arbiter.step(
            ArbiterEvent::HumanInput { source: InputSource::AiInjected, actor_id: "ai".into() },
            ts + 3,
        );
        if arbiter.state() != before || arbiter.authorize_ai_action().is_ok() {
            injected_changed_state += 1;
        }
        // 人类交还控制权后，AI 首个动作前必须重观测。
        arbiter
            .step(ArbiterEvent::HumanReturnControl { actor_id: "human".into() }, ts + 4)
            .expect("交还控制权失败");
        let before_observe = arbiter.authorize_ai_action();
        if before_observe != Err(AiActionBlocked::ObserveRequired) {
            observe_violations += 1;
        }
        arbiter.step(ArbiterEvent::AiObserve, ts + 5).expect("重观测失败");
        if arbiter.authorize_ai_action().is_err() {
            observe_violations += 1;
        }
        if arbiter.state() != ControlState::AiActive {
            observe_violations += 1;
        }
    }
    let residual_total = residual + injected_changed_state;
    let observe_rate = 1.0 - observe_violations as f64 / total as f64;
    let pass_residual = residual_total == 0;
    let pass_observe = observe_rate == 1.0;
    println!(
        "{{\"metric_id\":\"C1.2\",\"name\":\"抢占后 AI 动作残留\",\"unit\":\"count\",\"target\":\"0\",\"value\":{residual_total},\"samples\":{total},\"scope\":\"arbiter_state_only\",\"pass\":{pass_residual}}}"
    );
    println!(
        "{{\"metric_id\":\"C1.4\",\"name\":\"交还后 AI 首个动作前重观测\",\"unit\":\"ratio\",\"target\":\"100%\",\"value\":{observe_rate:.4},\"samples\":{total},\"scope\":\"arbiter_state_only\",\"pass\":{pass_observe}}}"
    );
    if !pass_residual || !pass_observe {
        std::process::exit(1);
    }
}
