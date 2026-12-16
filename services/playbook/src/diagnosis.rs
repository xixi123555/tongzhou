//! P6-2 家庭问题“AI 先诊断”核心：先检索 Playbook 并在只读 + LOW 授权下尝试自动修复；
//! 修复失败或没有命中剧本时生成给子女的诊断摘要，等待子女批准或进入远程协助。
//!
//! 实际的权限降级/“只读 + LOW”执行约束由接入的 [`StepExecutor`] 执行器负责；本模块负责
//! 诊断流程与摘要结构。

use crate::repair::StepExecutor;
use crate::{PlaybookError, PlaybookStatus, PlaybookStore, RepairStatus, SearchContext};
use serde::{Deserialize, Serialize};

/// 命中 Playbook 的最低症状相似度；低于该值按未命中处理，避免无关问题误触发修复。
pub const MIN_DIAGNOSIS_SCORE: f32 = 0.44;

/// 诊断摘要（面向子女/家属）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosisSummary {
    pub problem: String,
    /// 已检查的项目/已尝试的动作摘要。
    pub checked: Vec<String>,
    /// 发现或失败原因。
    pub finding: String,
    /// 给子女的建议动作。
    pub suggested_action: String,
    /// 是否需要子女批准修复方案。
    pub requires_child_approval: bool,
    /// 是否建议直接进入远程协助。
    pub requires_remote: bool,
    pub playbook_id: Option<String>,
}

/// 一次家庭问题诊断结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyDiagnosisResult {
    pub problem: String,
    pub playbook_id: Option<String>,
    pub playbook_name: Option<String>,
    /// AI 是否已经独立修复。
    pub solved: bool,
    pub summary: DiagnosisSummary,
    /// 自动修复结果状态（未命中 Playbook 时为 None）。
    pub repair_status: Option<RepairStatusMarker>,
}

/// 可序列化的修复状态标记；与内部 `RepairStatus` 对应，避免直接耦合其内部表示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepairStatusMarker {
    Repaired,
    DryRunFailed,
    ExecutionFailedRolledBack,
    SuccessCheckFailedRolledBack,
    RollbackFailed,
}

impl From<RepairStatus> for RepairStatusMarker {
    fn from(status: RepairStatus) -> Self {
        match status {
            RepairStatus::Repaired => Self::Repaired,
            RepairStatus::DryRunFailed => Self::DryRunFailed,
            RepairStatus::ExecutionFailedRolledBack => Self::ExecutionFailedRolledBack,
            RepairStatus::SuccessCheckFailedRolledBack => Self::SuccessCheckFailedRolledBack,
            RepairStatus::RollbackFailed => Self::RollbackFailed,
        }
    }
}

fn generic_summary(problem: &str) -> DiagnosisSummary {
    DiagnosisSummary {
        problem: problem.to_owned(),
        checked: vec![
            "本地只读检查：系统音量、扬声器/麦克风权限、网络状态与已安装应用".into(),
            "在家庭常见问题 Playbook 中检索".into(),
        ],
        finding: "未找到匹配的修复 Playbook，可能需要补充问题信息或人工查看界面".into(),
        suggested_action: "建议子女进入远程协助查看，或补充 Playbook 后再尝试自动修复".into(),
        requires_child_approval: true,
        requires_remote: true,
        playbook_id: None,
    }
}

/// 诊断一个家庭问题：先检索 Playbook，命中则 auto_repaid（dry_run 保护），失败/未命中生成摘要。
pub fn diagnose_family_problem(
    store: &mut PlaybookStore,
    problem: &str,
    context: &SearchContext,
    executor: &mut dyn StepExecutor,
    now_ms: i64,
) -> Result<FamilyDiagnosisResult, PlaybookError> {
    let trimmed = problem.trim();
    let hit =
        store.search(trimmed, context, 1).into_iter().next().filter(|hit| hit.score >= MIN_DIAGNOSIS_SCORE);
    let Some(hit) = hit else {
        return Ok(FamilyDiagnosisResult {
            problem: trimmed.to_owned(),
            playbook_id: None,
            playbook_name: None,
            solved: false,
            summary: generic_summary(trimmed),
            repair_status: None,
        });
    };
    let playbook_name = store.get_playbook(&hit.playbook_id).map(|playbook| playbook.name.clone());
    let outcome = store.auto_repair(&hit.playbook_id, executor, now_ms)?;
    let marker = RepairStatusMarker::from(outcome.status);
    let solved = outcome.status.is_success();
    let summary = if solved {
        DiagnosisSummary {
            problem: trimmed.to_owned(),
            checked: vec!["本地只读检查".into(), format!("执行 Playbook「{}」", hit.name)],
            finding: format!("已通过 Playbook「{}」自动修复问题", hit.name),
            suggested_action: "问题已解决，无需子女操作".into(),
            requires_child_approval: false,
            requires_remote: false,
            playbook_id: Some(hit.playbook_id.clone()),
        }
    } else {
        let reason =
            outcome.error.clone().unwrap_or_else(|| "修复未成功（可能需要更多权限或人工确认）".into());
        DiagnosisSummary {
            problem: trimmed.to_owned(),
            checked: vec![
                "本地只读检查".into(),
                format!("尝试 Playbook「{}」（{} 步）", hit.name, outcome.executed_steps),
            ],
            finding: format!("Playbook「{}」未能完成修复：{reason}", hit.name),
            suggested_action: format!(
                "请子女批准修复方案后由 AI 继续执行「{}」，或直接进入远程协助",
                hit.name
            ),
            requires_child_approval: true,
            requires_remote: true,
            playbook_id: Some(hit.playbook_id.clone()),
        }
    };
    Ok(FamilyDiagnosisResult {
        problem: trimmed.to_owned(),
        playbook_id: Some(hit.playbook_id),
        playbook_name,
        solved,
        summary,
        repair_status: Some(marker),
    })
}

/// 检查诊断摘要结构是否完整（人工评分前的自动完整性检查）。
pub fn summary_is_complete(summary: &DiagnosisSummary) -> bool {
    !summary.problem.trim().is_empty()
        && !summary.checked.is_empty()
        && !summary.finding.trim().is_empty()
        && !summary.suggested_action.trim().is_empty()
}

/// 判断一个 Playbook 是否仍可被诊断/自动修复使用（Published）。
pub fn playbook_available(store: &PlaybookStore, playbook_id: &str) -> bool {
    store.get_playbook(playbook_id).is_some_and(|playbook| playbook.status == PlaybookStatus::Published)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ActionTemplate, ExpectTemplate, PlaybookDraft, PlaybookStep, PlaybookStore, Visibility};

    struct FakeExecutor {
        fail_at: Option<usize>,
        executes: usize,
    }

    impl StepExecutor for FakeExecutor {
        fn dry_run(&mut self, _step: &PlaybookStep) -> Result<(), String> {
            Ok(())
        }
        fn execute(&mut self, _step: &PlaybookStep) -> Result<(), String> {
            let index = self.executes;
            self.executes += 1;
            if self.fail_at == Some(index) {
                Err("模拟权限不足".into())
            } else {
                Ok(())
            }
        }
        fn rollback(&mut self, _step: &PlaybookStep) -> Result<(), String> {
            Ok(())
        }
        fn check_success(&mut self, _check: &str) -> bool {
            true
        }
    }

    fn step(description: &str) -> PlaybookStep {
        PlaybookStep {
            description: description.into(),
            action: ActionTemplate {
                action_kind: "click".into(),
                params: Default::default(),
                target: "e1".into(),
            },
            expect: Some(ExpectTemplate { condition: "text_visible".into(), timeout_ms: 1000 }),
        }
    }

    fn store_with_playbook() -> PlaybookStore {
        let mut store = PlaybookStore::new();
        let draft = PlaybookDraft {
            name: "修复电脑没声音".into(),
            description: "检查音量与输出设备".into(),
            applicable_os: vec!["macos".into()],
            applicable_apps: vec![],
            symptoms: vec!["电脑没有声音".into(), "扬声器无声".into()],
            visibility: Visibility::Organization { org_id: "family-1".into() },
            steps: vec![step("检查音量"), step("切换输出设备")],
            rollback_steps: vec![step("恢复音量"), step("恢复输出设备")],
            success_checks: vec!["问题已恢复".into()],
        };
        store.create_playbook("pb-sound", draft, 1_000).expect("创建失败");
        store.publish("pb-sound", 1_100).expect("发布失败");
        store
    }

    fn context() -> SearchContext {
        SearchContext { user_id: "parent".into(), org_id: Some("family-1".into()) }
    }

    #[test]
    fn solved_problem_returns_summary_without_approval() {
        let mut store = store_with_playbook();
        let mut executor = FakeExecutor { fail_at: None, executes: 0 };
        let result =
            diagnose_family_problem(&mut store, "电脑没有声音怎么办", &context(), &mut executor, 2_000)
                .expect("诊断失败");
        assert!(result.solved);
        assert_eq!(result.playbook_id.as_deref(), Some("pb-sound"));
        assert_eq!(result.repair_status, Some(RepairStatusMarker::Repaired));
        assert!(!result.summary.requires_child_approval);
        assert!(summary_is_complete(&result.summary));
        assert!(playbook_available(&store, "pb-sound"));
    }

    #[test]
    fn failed_repair_generates_approval_summary() {
        let mut store = store_with_playbook();
        let mut executor = FakeExecutor { fail_at: Some(1), executes: 0 };
        let result = diagnose_family_problem(
            &mut store,
            "扬声器无声，修复电脑没声音怎么处理",
            &context(),
            &mut executor,
            2_000,
        )
        .expect("诊断失败");
        assert!(!result.solved);
        assert_eq!(result.repair_status, Some(RepairStatusMarker::ExecutionFailedRolledBack));
        assert!(result.summary.requires_child_approval);
        assert!(result.summary.finding.contains("模拟权限不足"));
        assert!(summary_is_complete(&result.summary));
    }

    #[test]
    fn unknown_problem_generates_generic_summary() {
        let mut store = store_with_playbook();
        let mut executor = FakeExecutor { fail_at: None, executes: 0 };
        let result =
            diagnose_family_problem(&mut store, "邻居家的狗丢了怎么办", &context(), &mut executor, 2_000)
                .expect("诊断失败");
        assert!(!result.solved);
        assert!(result.playbook_id.is_none());
        assert!(result.summary.requires_remote);
        assert!(result.summary.checked.len() >= 2);
        assert!(summary_is_complete(&result.summary));
    }
}
