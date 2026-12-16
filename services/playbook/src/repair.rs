//! Playbook 自动修复（P7-3 核心）：dry_run 校验 → 执行步骤 → 成功校验；失败自动回滚并统计
//! 成功率，连续低成功率（运行 ≥5 次且成功率 <70%）自动下线待审。
//!
//! 真正的动作执行由调用方实现 [`StepExecutor`]（生产环境接 `tz-action`/网关），本模块只
//! 负责修复编排、回滚顺序与统计规则。

use crate::{Playbook, PlaybookError, PlaybookStatus, PlaybookStep, PlaybookStore};

/// 自动修复结果状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairStatus {
    Repaired,
    DryRunFailed,
    ExecutionFailedRolledBack,
    SuccessCheckFailedRolledBack,
    RollbackFailed,
}

impl RepairStatus {
    pub fn is_success(self) -> bool {
        matches!(self, RepairStatus::Repaired)
    }
}

/// 一次自动修复的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairOutcome {
    pub playbook_id: String,
    pub status: RepairStatus,
    pub executed_steps: usize,
    pub rolled_back_steps: usize,
    pub failed_step: Option<usize>,
    pub error: Option<String>,
    /// 本次运行后 Playbook 是否因成功率过低被自动下线。
    pub auto_disabled: bool,
}

/// 修复步骤执行器；由接入真实动作引擎或测试替身实现。
pub trait StepExecutor {
    /// 只做定位/策略/前置校验，不产生副作用。
    fn dry_run(&mut self, step: &PlaybookStep) -> Result<(), String>;
    /// 执行一步动作；失败时调用方会自动回滚已执行步骤。
    fn execute(&mut self, step: &PlaybookStep) -> Result<(), String>;
    /// 回滚一步；顺序由 `auto_repair` 保证与执行相反。
    fn rollback(&mut self, step: &PlaybookStep) -> Result<(), String>;
    /// 判断一项成功校验是否成立。
    fn check_success(&mut self, check: &str) -> bool;
}

fn rollback_executed(
    playbook: &Playbook,
    executed_steps: usize,
    executor: &mut dyn StepExecutor,
) -> Result<usize, String> {
    let mut rolled = 0usize;
    if playbook.rollback_steps.len() == playbook.steps.len() {
        // 回滚步骤与执行步骤一一对应时，只回滚已执行的部分（倒序）。
        for index in (0..executed_steps).rev() {
            executor
                .rollback(&playbook.rollback_steps[index])
                .map_err(|error| format!("回滚第 {} 步失败: {error}", index + 1))?;
            rolled += 1;
        }
    } else {
        // 未提供逐步对应回滚时，倒序执行全部回滚步骤。
        for (index, step) in playbook.rollback_steps.iter().enumerate().rev() {
            executor.rollback(step).map_err(|error| format!("回滚第 {} 步失败: {error}", index + 1))?;
            rolled += 1;
        }
    }
    Ok(rolled)
}

impl PlaybookStore {
    /// 对指定 Playbook 执行自动修复（仅允许 Published）。
    pub fn auto_repair(
        &mut self,
        playbook_id: &str,
        executor: &mut dyn StepExecutor,
        now_ms: i64,
    ) -> Result<RepairOutcome, PlaybookError> {
        let playbook = self
            .get_playbook(playbook_id)
            .cloned()
            .ok_or_else(|| PlaybookError::NotFound(playbook_id.to_owned()))?;
        if playbook.status != PlaybookStatus::Published {
            return Err(PlaybookError::InvalidState(playbook.status));
        }

        // 1. 所有步骤先 dry_run 校验，任一失败不执行任何副作用。
        for (index, step) in playbook.steps.iter().enumerate() {
            if let Err(error) = executor.dry_run(step) {
                let auto_disabled = self.record_repair_run(playbook_id, false, now_ms);
                return Ok(RepairOutcome {
                    playbook_id: playbook_id.to_owned(),
                    status: RepairStatus::DryRunFailed,
                    executed_steps: 0,
                    rolled_back_steps: 0,
                    failed_step: Some(index),
                    error: Some(error),
                    auto_disabled,
                });
            }
        }

        // 2. 执行步骤。
        let mut executed_steps = 0usize;
        let mut execution_failure: Option<(RepairStatus, usize, String)> = None;
        for (index, step) in playbook.steps.iter().enumerate() {
            match executor.execute(step) {
                Ok(()) => executed_steps += 1,
                Err(error) => {
                    execution_failure = Some((
                        RepairStatus::ExecutionFailedRolledBack,
                        index,
                        format!("执行第 {} 步失败: {error}", index + 1),
                    ));
                    break;
                }
            }
        }

        // 3. 执行成功后再检查成功条件；不成立同样回滚。
        if execution_failure.is_none() {
            if let Some(check) = playbook.success_checks.iter().find(|check| !executor.check_success(check)) {
                execution_failure = Some((
                    RepairStatus::SuccessCheckFailedRolledBack,
                    playbook.steps.len(),
                    format!("成功校验失败: {check}"),
                ));
            }
        }

        if let Some((status, failed_step, error)) = execution_failure {
            let rollback = rollback_executed(&playbook, executed_steps, executor);
            let (status, rolled_back_steps, combined_error) = match rollback {
                Ok(rolled_back) => (status, rolled_back, error),
                Err(rollback_error) => (
                    RepairStatus::RollbackFailed,
                    // 回滚中途失败，不能声称已回滚全部步骤；记录失败信息。
                    0,
                    format!("{error}; {rollback_error}"),
                ),
            };
            let auto_disabled = self.record_repair_run(playbook_id, false, now_ms);
            return Ok(RepairOutcome {
                playbook_id: playbook_id.to_owned(),
                status,
                executed_steps,
                rolled_back_steps,
                failed_step: Some(failed_step),
                error: Some(combined_error),
                auto_disabled,
            });
        }

        let auto_disabled = self.record_repair_run(playbook_id, true, now_ms);
        Ok(RepairOutcome {
            playbook_id: playbook_id.to_owned(),
            status: RepairStatus::Repaired,
            executed_steps,
            rolled_back_steps: 0,
            failed_step: None,
            error: None,
            auto_disabled,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ActionTemplate, ExpectTemplate, PlaybookDraft, PlaybookStep, Visibility};

    #[derive(Default)]
    struct FakeExecutor {
        dry_run_fail_at: Option<usize>,
        execute_fail_at: Option<usize>,
        rollback_fail_at: Option<usize>,
        failed_checks: Vec<String>,
        dry_runs: usize,
        executes: usize,
        rollbacks: usize,
        executed_descriptions: Vec<String>,
        rolled_back_descriptions: Vec<String>,
    }

    impl StepExecutor for FakeExecutor {
        fn dry_run(&mut self, _step: &PlaybookStep) -> Result<(), String> {
            let index = self.dry_runs;
            self.dry_runs += 1;
            if self.dry_run_fail_at == Some(index) {
                Err("dry_run 定位失败".into())
            } else {
                Ok(())
            }
        }

        fn execute(&mut self, step: &PlaybookStep) -> Result<(), String> {
            let index = self.executes;
            self.executes += 1;
            if self.execute_fail_at == Some(index) {
                Err("执行失败".into())
            } else {
                self.executed_descriptions.push(step.description.clone());
                Ok(())
            }
        }

        fn rollback(&mut self, step: &PlaybookStep) -> Result<(), String> {
            let index = self.rollbacks;
            self.rollbacks += 1;
            if self.rollback_fail_at == Some(index) {
                Err("回滚失败".into())
            } else {
                self.rolled_back_descriptions.push(step.description.clone());
                Ok(())
            }
        }

        fn check_success(&mut self, check: &str) -> bool {
            !self.failed_checks.iter().any(|failed| failed == check)
        }
    }

    fn step(description: &str, kind: &str) -> PlaybookStep {
        PlaybookStep {
            description: description.into(),
            action: ActionTemplate {
                action_kind: kind.into(),
                params: Default::default(),
                target: "e1".into(),
            },
            expect: Some(ExpectTemplate { condition: "text_visible".into(), timeout_ms: 1000 }),
        }
    }

    fn draft() -> PlaybookDraft {
        PlaybookDraft {
            name: "测试修复".into(),
            description: "两步骤修复".into(),
            applicable_os: vec!["macos".into()],
            applicable_apps: vec![],
            symptoms: vec!["测试问题".into()],
            visibility: Visibility::Organization { org_id: "org-1".into() },
            steps: vec![step("第一步", "click"), step("第二步", "invoke")],
            rollback_steps: vec![step("回滚第一步", "invoke"), step("回滚第二步", "click")],
            success_checks: vec!["问题已恢复".into()],
        }
    }

    fn store_with_playbook() -> PlaybookStore {
        let mut store = PlaybookStore::new();
        store.create_playbook("pb-repair", draft(), 1_000).expect("创建失败");
        store.publish("pb-repair", 1_100).expect("发布失败");
        store
    }

    #[test]
    fn successful_repair_records_stats() {
        let mut store = store_with_playbook();
        let mut executor = FakeExecutor::default();
        let outcome = store.auto_repair("pb-repair", &mut executor, 2_000).expect("修复调用失败");
        assert_eq!(outcome.status, RepairStatus::Repaired);
        assert!(outcome.status.is_success());
        assert_eq!(outcome.executed_steps, 2);
        assert_eq!(executor.executed_descriptions, vec!["第一步", "第二步"]);
        let stats = store.stats("pb-repair").expect("缺少统计");
        assert_eq!(stats.runs, 1);
        assert_eq!(stats.successes, 1);
        assert!((stats.success_rate() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn dry_run_failure_prevents_execution() {
        let mut store = store_with_playbook();
        let mut executor = FakeExecutor { dry_run_fail_at: Some(1), ..Default::default() };
        let outcome = store.auto_repair("pb-repair", &mut executor, 2_000).expect("修复调用失败");
        assert_eq!(outcome.status, RepairStatus::DryRunFailed);
        assert_eq!(outcome.failed_step, Some(1));
        assert_eq!(executor.executes, 0, "dry_run 失败后不能执行任何步骤");
        assert_eq!(executor.rollbacks, 0);
        assert_eq!(store.stats("pb-repair").unwrap().successes, 0);
    }

    #[test]
    fn execution_failure_rolls_back_in_reverse_order() {
        let mut store = store_with_playbook();
        let mut executor = FakeExecutor { execute_fail_at: Some(1), ..Default::default() };
        let outcome = store.auto_repair("pb-repair", &mut executor, 2_000).expect("修复调用失败");
        assert_eq!(outcome.status, RepairStatus::ExecutionFailedRolledBack);
        assert_eq!(outcome.executed_steps, 1);
        assert_eq!(outcome.rolled_back_steps, 1);
        assert_eq!(executor.rolled_back_descriptions, vec!["回滚第一步"]);
        assert!(!outcome.auto_disabled);
    }

    #[test]
    fn rollback_failure_is_reported() {
        let mut store = store_with_playbook();
        let mut executor =
            FakeExecutor { execute_fail_at: Some(1), rollback_fail_at: Some(0), ..Default::default() };
        let outcome = store.auto_repair("pb-repair", &mut executor, 2_000).expect("修复调用失败");
        assert_eq!(outcome.status, RepairStatus::RollbackFailed);
        assert!(outcome.error.unwrap_or_default().contains("回滚第 1 步失败"));
        assert_eq!(outcome.rolled_back_steps, 0);
    }

    #[test]
    fn success_check_failure_triggers_rollback() {
        let mut store = store_with_playbook();
        let mut executor =
            FakeExecutor { failed_checks: vec!["问题已恢复".into()], ..Default::default() };
        let outcome = store.auto_repair("pb-repair", &mut executor, 2_000).expect("修复调用失败");
        assert_eq!(outcome.status, RepairStatus::SuccessCheckFailedRolledBack);
        assert_eq!(outcome.executed_steps, 2);
        assert_eq!(outcome.rolled_back_steps, 2);
        // 一一对应回滚时倒序：先回滚第二步，再回滚第一步。
        assert_eq!(executor.rolled_back_descriptions, vec!["回滚第二步", "回滚第一步"]);
    }

    #[test]
    fn low_success_rate_auto_disables_playbook() {
        let mut store = store_with_playbook();
        for run in 0..5 {
            let mut executor = FakeExecutor { execute_fail_at: Some(0), ..Default::default() };
            let outcome = store.auto_repair("pb-repair", &mut executor, 2_000 + run).expect("修复调用失败");
            assert!(!outcome.status.is_success());
            assert_eq!(outcome.auto_disabled, run == 4, "第 5 次失败后应自动下线");
        }
        assert_eq!(store.get_playbook("pb-repair").unwrap().status, PlaybookStatus::Disabled);
        assert!(store
            .search(
                "测试问题",
                &crate::SearchContext { user_id: "u".into(), org_id: Some("org-1".into()) },
                3
            )
            .is_empty());
    }
}
