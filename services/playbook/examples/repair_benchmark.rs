//! P7-3 自动修复基准：在 10 个 Playbook ×5 个覆盖用例上模拟 dry_run→执行→失败回滚，统计
//! 自动修复成功率与回滚成功率（本基准用合成执行器，不代表真实应用操作）。
//! 用法：`cargo run --release -p tz-playbook --example repair_benchmark`

use std::collections::HashMap;
use tz_playbook::{
    ActionTemplate, ExpectTemplate, PlaybookDraft, PlaybookStep, PlaybookStore, RepairStatus, SearchContext,
    StepExecutor, Visibility,
};

struct SimExecutor {
    should_fail: bool,
    failed_once: bool,
    executed: usize,
    rollbacks: usize,
}

impl StepExecutor for SimExecutor {
    fn dry_run(&mut self, _step: &PlaybookStep) -> Result<(), String> {
        Ok(())
    }
    fn execute(&mut self, _step: &PlaybookStep) -> Result<(), String> {
        self.executed += 1;
        if self.should_fail && !self.failed_once && self.executed >= 2 {
            self.failed_once = true;
            Err("模拟执行失败".into())
        } else {
            Ok(())
        }
    }
    fn rollback(&mut self, _step: &PlaybookStep) -> Result<(), String> {
        self.rollbacks += 1;
        Ok(())
    }
    fn check_success(&mut self, _check: &str) -> bool {
        true
    }
}

fn step(description: &str) -> PlaybookStep {
    PlaybookStep {
        description: description.into(),
        action: ActionTemplate { action_kind: "click".into(), params: HashMap::new(), target: "e1".into() },
        expect: Some(ExpectTemplate { condition: "text_visible".into(), timeout_ms: 1000 }),
    }
}

fn main() {
    let dataset: serde_json::Value =
        serde_json::from_str(include_str!("../../../bench/repair/dataset.json")).expect("数据集格式错误");
    let playbooks = dataset["playbooks"].as_array().expect("缺少 playbooks");
    let cases = dataset["cases"].as_array().expect("缺少 cases");
    let uncovered = dataset["uncovered"].as_array().map(|items| items.len()).unwrap_or(0);
    let mut store = PlaybookStore::new();
    for playbook in playbooks {
        let id = playbook["id"].as_str().expect("缺少 Playbook id");
        let symptoms: Vec<String> = playbook["symptoms"]
            .as_array()
            .map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let draft = PlaybookDraft {
            name: playbook["name"].as_str().unwrap_or(id).to_owned(),
            description: "自动修复基准 Playbook".into(),
            applicable_os: vec!["windows11".into()],
            applicable_apps: Vec::new(),
            symptoms,
            visibility: Visibility::Organization { org_id: "org-1".into() },
            steps: vec![step("打开设置"), step("执行修复")],
            rollback_steps: vec![step("回滚设置"), step("回滚修复")],
            success_checks: vec!["问题已恢复".into()],
        };
        store.create_playbook(id, draft, 1_000).expect("创建夹具失败");
        store.publish(id, 1_100).expect("发布夹具失败");
    }
    let context = SearchContext { user_id: "user-1".into(), org_id: Some("org-1".into()) };
    let mut covered = 0usize;
    let mut repaired = 0usize;
    let mut rollback_attempts = 0usize;
    let mut rollback_successes = 0usize;
    let mut retrieval_mismatches = 0usize;
    for case in cases {
        let problem = case["problem"].as_str().expect("缺少问题文本");
        let expected = case["expected_id"].as_str().expect("缺少期望 Playbook");
        let simulate_failure = case["simulate"].as_str().unwrap_or("success") == "failure";
        covered += 1;
        let hit = store.search(problem, &context, 1).into_iter().next();
        if hit.as_ref().map(|hit| hit.playbook_id.as_str()) != Some(expected) {
            retrieval_mismatches += 1;
            continue;
        }
        let mut executor =
            SimExecutor { should_fail: simulate_failure, failed_once: false, executed: 0, rollbacks: 0 };
        let outcome = store.auto_repair(expected, &mut executor, 2_000).expect("自动修复调用失败");
        if outcome.status.is_success() {
            repaired += 1;
        }
        if simulate_failure {
            rollback_attempts += 1;
            if outcome.status == RepairStatus::ExecutionFailedRolledBack && executor.rollbacks > 0 {
                rollback_successes += 1;
            }
        }
    }
    let success_rate = repaired as f64 / covered.max(1) as f64;
    let rollback_rate = rollback_successes as f64 / rollback_attempts.max(1) as f64;
    let success_ok = covered >= 50 && success_rate >= 0.80 && retrieval_mismatches == 0;
    let rollback_ok = rollback_attempts > 0 && rollback_successes == rollback_attempts;
    println!(
        "{{\"metric_id\":\"P7-3-success\",\"name\":\"覆盖问题自动修复成功率（合成执行器）\",\"unit\":\"ratio\",\"target\":\">=0.80\",\"value\":{success_rate:.4},\"samples\":{covered},\"uncovered\":{uncovered},\"retrieval_mismatches\":{retrieval_mismatches},\"pass\":{success_ok}}}"
    );
    println!(
        "{{\"metric_id\":\"P7-3-rollback\",\"name\":\"自动修复失败回滚成功率（合成执行器）\",\"unit\":\"ratio\",\"target\":\"1.0\",\"value\":{rollback_rate:.4},\"samples\":{rollback_attempts},\"pass\":{rollback_ok}}}"
    );
    if !(success_ok && rollback_ok) {
        std::process::exit(1);
    }
}
