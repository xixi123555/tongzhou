//! 人类输入抢占 AI 控制权的延迟测量（P4-1 / C1.1）：
//! 测量从仲裁器收到人类物理输入到状态切回 HUMAN_ACTIVE 的处理开销（不含 OS 输入采集与网络）。
//! 用法：`cargo run --release -p tz-arbiter --example preempt_latency`

use std::time::Instant;
use tz_arbiter::{ArbiterEvent, ControlArbiter, Effect, InputSource};
use tz_types::tz::event::v1::ControlState;

fn main() {
    // 预热。
    for _ in 0..50 {
        let mut arbiter = ControlArbiter::new("warmup", "ai-1");
        arbiter
            .step(ArbiterEvent::AiTakeoverRequest { approved: true, actor_id: "human".into() }, 1)
            .expect("接管失败");
        arbiter
            .step(ArbiterEvent::HumanInput { source: InputSource::HostPhysical, actor_id: "human".into() }, 2)
            .expect("抢占失败");
    }
    let samples = 1000usize;
    let mut micros: Vec<u128> = Vec::with_capacity(samples);
    for index in 0..samples {
        let mut arbiter = ControlArbiter::new(format!("s-{index}"), "ai-1");
        arbiter
            .step(ArbiterEvent::AiTakeoverRequest { approved: true, actor_id: "human".into() }, 1)
            .expect("接管失败");
        // 清除“必须先观测”标记，模拟 AI 正在执行任务。
        arbiter.step(ArbiterEvent::AiObserve, 2).expect("观测失败");
        let started = Instant::now();
        let result = arbiter
            .step(ArbiterEvent::HumanInput { source: InputSource::HostPhysical, actor_id: "human".into() }, 3)
            .expect("抢占失败");
        micros.push(started.elapsed().as_nanos());
        assert!(result.effects.contains(&Effect::AiActionPreempted));
        assert_eq!(arbiter.state(), ControlState::HumanActive);
    }
    micros.sort_unstable();
    let percentile = |ratio: usize| micros[(samples * ratio / 100).min(samples - 1)] as f64 / 1_000_000.0;
    let p50 = percentile(50);
    let p99 = percentile(99);
    let pass = p99 <= 100.0;
    println!(
        "{{\"metric_id\":\"C1.1\",\"name\":\"人类输入抢占 AI 的延迟 p99\",\"unit\":\"ms\",\"target\":\"<=100\",\"value\":{p99:.4},\"p50\":{p50:.4},\"samples\":{samples},\"pass\":{pass},\"env\":{{\"profile\":\"local\",\"host\":\"macOS-arm64\",\"scope\":\"arbiter_step_only\"}}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
