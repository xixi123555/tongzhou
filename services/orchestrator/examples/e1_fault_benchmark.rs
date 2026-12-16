//! P5-1 / E1 故障注入基准：在断网、设备重启、设备离线、审批超时/批准、人工交接、
//! 截止时间超时、心跳超时等场景下验证任务状态机不卡死在 RUNNING，最终状态符合预期。
//! 用法：`cargo run --release -p tz-orchestrator --example e1_fault_benchmark`

use tz_orchestrator::{CreateTask, OrchestratorConfig, TaskOrchestrator};
use tz_types::tz::task::v1::TaskStatus;

const CASES: usize = 13; // 13 × 8 类场景 = 104 个样本
const SCENARIOS: usize = 8;

fn create_task(orchestrator: &mut TaskOrchestrator, id: &str, device: &str, now: i64, deadline: i64) {
    orchestrator
        .create_task(
            CreateTask {
                task_id: id.into(),
                host_device_id: device.into(),
                instruction: format!("故障注入测试 {id}"),
                grant_id: "grant-e1".into(),
                deadline_ts_ms: deadline,
            },
            now,
        )
        .expect("创建任务失败");
}

fn status(orchestrator: &TaskOrchestrator, id: &str) -> TaskStatus {
    TaskStatus::try_from(orchestrator.task(id).expect("任务不存在").status).expect("未知状态")
}

fn run_case(scenario: usize, case: usize) -> bool {
    let id = format!("e1-{scenario}-{case}");
    let device = format!("device-{scenario}-{case}");
    let now = 1_000i64 + case as i64 * 100;
    match scenario {
        // 运行中断网：可重试回到 QUEUED，重新开始后完成。
        0 => {
            let mut orchestrator = TaskOrchestrator::default();
            create_task(&mut orchestrator, &id, &device, now, now + 10_000);
            orchestrator.tick(now + 10);
            orchestrator.on_network_lost(&id, now + 20).expect("网络中断处理失败");
            orchestrator.tick(now + 30);
            let _ = orchestrator.complete(&id, "retry-succeeded", now + 40);
            status(&orchestrator, &id) == TaskStatus::Succeeded
        }
        // 设备重启：重试次数用尽后失败，不卡在 RUNNING。
        1 => {
            let mut orchestrator = TaskOrchestrator::new(OrchestratorConfig {
                max_attempts: 2,
                ..OrchestratorConfig::default()
            });
            create_task(&mut orchestrator, &id, &device, now, now + 10_000);
            orchestrator.tick(now + 10);
            orchestrator.on_device_rebooted(&id, now + 20).expect("设备重启处理失败");
            orchestrator.tick(now + 30);
            orchestrator.on_device_rebooted(&id, now + 40).expect("设备重启处理失败");
            status(&orchestrator, &id) == TaskStatus::Failed
        }
        // 设备离线：QUEUED 等待上线，上线后运行并完成。
        2 => {
            let mut orchestrator = TaskOrchestrator::default();
            orchestrator.set_device_online(&device, false, now + 5).expect("设备离线失败");
            create_task(&mut orchestrator, &id, &device, now, now + 10_000);
            orchestrator.tick(now + 10);
            let waiting = status(&orchestrator, &id) == TaskStatus::Queued;
            orchestrator.set_device_online(&device, true, now + 20).expect("设备上线失败");
            let _ = orchestrator.complete(&id, "online-succeeded", now + 30);
            waiting && status(&orchestrator, &id) == TaskStatus::Succeeded
        }
        // 审批超时：WAITING_APPROVAL → FAILED。
        3 => {
            let mut orchestrator = TaskOrchestrator::default();
            create_task(&mut orchestrator, &id, &device, now, now + 10_000);
            orchestrator.tick(now + 10);
            orchestrator.request_approval(&id, "ap-e1", now + 50, now + 20).expect("请求审批失败");
            orchestrator.tick(now + 51);
            status(&orchestrator, &id) == TaskStatus::Failed
        }
        // 审批批准：WAITING_APPROVAL → RUNNING → SUCCEEDED。
        4 => {
            let mut orchestrator = TaskOrchestrator::default();
            create_task(&mut orchestrator, &id, &device, now, now + 10_000);
            orchestrator.tick(now + 10);
            orchestrator.request_approval(&id, "ap-e1", now + 1_000, now + 20).expect("请求审批失败");
            orchestrator.resolve_approval(&id, true, now + 30).expect("审批失败");
            let _ = orchestrator.complete(&id, "approved-succeeded", now + 40);
            status(&orchestrator, &id) == TaskStatus::Succeeded
        }
        // 人工交接后交还：RUNNING → WAITING_HUMAN → RUNNING → SUCCEEDED。
        5 => {
            let mut orchestrator = TaskOrchestrator::default();
            create_task(&mut orchestrator, &id, &device, now, now + 10_000);
            orchestrator.tick(now + 10);
            orchestrator.request_handoff(&id, "captcha", now + 20).expect("请求交接失败");
            orchestrator.resume_from_handoff(&id, now + 30).expect("交还失败");
            let _ = orchestrator.complete(&id, "handoff-succeeded", now + 40);
            status(&orchestrator, &id) == TaskStatus::Succeeded
        }
        // 截止时间超时：QUEUED → FAILED。
        6 => {
            let mut orchestrator = TaskOrchestrator::default();
            create_task(&mut orchestrator, &id, &device, now, now + 50);
            orchestrator.tick(now + 60);
            status(&orchestrator, &id) == TaskStatus::Failed
        }
        // 心跳超时：RUNNING 不再卡住，尝试次数用尽后 FAILED。
        _ => {
            let mut orchestrator = TaskOrchestrator::new(OrchestratorConfig {
                max_attempts: 1,
                heartbeat_timeout_ms: 30,
                ..OrchestratorConfig::default()
            });
            create_task(&mut orchestrator, &id, &device, now, now + 10_000);
            orchestrator.tick(now + 10);
            orchestrator.tick(now + 50);
            status(&orchestrator, &id) == TaskStatus::Failed
        }
    }
}

fn main() {
    let mut correct = 0usize;
    let mut total = 0usize;
    let mut stuck_running = 0usize;
    for scenario in 0..SCENARIOS {
        for case in 0..CASES {
            total += 1;
            if run_case(scenario, case) {
                correct += 1;
            }
        }
    }
    // 额外采样：任何非终态任务在截止时间/心跳超时后都不应停在 RUNNING。
    for case in 0..CASES {
        let mut orchestrator = TaskOrchestrator::new(OrchestratorConfig {
            max_attempts: 1,
            heartbeat_timeout_ms: 20,
            ..OrchestratorConfig::default()
        });
        let id = format!("e1-stuck-{case}");
        let device = format!("device-stuck-{case}");
        let now = 2_000i64 + case as i64 * 100;
        create_task(&mut orchestrator, &id, &device, now, now + 10_000);
        orchestrator.tick(now + 10);
        orchestrator.tick(now + 100);
        if status(&orchestrator, &id) == TaskStatus::Running {
            stuck_running += 1;
        }
    }
    let rate = correct as f64 / total.max(1) as f64;
    let pass = correct == total && total >= 100 && stuck_running == 0;
    println!(
        "{{\"metric_id\":\"E1\",\"name\":\"异步任务故障注入状态正确率\",\"unit\":\"ratio\",\"target\":\"100%\",\"value\":{rate:.4},\"samples\":{total},\"stuck_running\":{stuck_running},\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
