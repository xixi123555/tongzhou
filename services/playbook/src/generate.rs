//! P7-2 从会话/示范生成 Playbook 草稿：把记录下来的动作序列泛化为参数化步骤，
//! 保留每步 expect、回滚步骤与成功校验，生成 Draft 供人工审核后发布。
//!
//! 当前为确定性泛化（目标选择器 + 参数占位符），LLM 生成与语义泛化接口留给后续接入；
//! 人工“示范给 AI 看”与 AI 成功任务都可转换成 [`DemoPlaybookInput`]。

use crate::{
    ActionTemplate, ExpectTemplate, PlaybookDraft, PlaybookError, PlaybookStep, PlaybookStore, Visibility,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 一条示范/成功任务中的动作记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedAction {
    #[serde(default)]
    pub description: String,
    pub action_kind: String,
    #[serde(default)]
    pub target_role: String,
    #[serde(default)]
    pub target_name: String,
    #[serde(default)]
    pub params: HashMap<String, String>,
    #[serde(default)]
    pub expect_condition: String,
    #[serde(default)]
    pub expect_timeout_ms: u32,
}

/// 生成 Playbook 的输入（来自人工示范或 AI 成功任务）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemoPlaybookInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub applicable_os: Vec<String>,
    #[serde(default)]
    pub applicable_apps: Vec<String>,
    #[serde(default)]
    pub symptoms: Vec<String>,
    pub visibility: Visibility,
    /// 需要替换为 `{{参数名}}` 的参数键；`target_name` 也支持参数化。
    #[serde(default)]
    pub parameters: Vec<String>,
    pub actions: Vec<RecordedAction>,
    #[serde(default)]
    pub rollback_actions: Vec<RecordedAction>,
    #[serde(default)]
    pub success_checks: Vec<String>,
}

fn generalize_action(input: &DemoPlaybookInput, action: &RecordedAction) -> PlaybookStep {
    let mut params = HashMap::new();
    for (key, value) in &action.params {
        if input.parameters.iter().any(|parameter| parameter == key) {
            params.insert(key.clone(), format!("{{{{{key}}}}}"));
        } else {
            params.insert(key.clone(), value.clone());
        }
    }
    if let Some(value) = params.get_mut("target_name") {
        if input.parameters.iter().any(|parameter| parameter == "target_name") {
            *value = "{{target_name}}".into();
        } else {
            *value = action.target_name.clone();
        }
    }
    let target = if input.parameters.iter().any(|parameter| parameter == "target_name") {
        match (action.target_role.trim(), action.target_name.trim()) {
            ("", "") => String::new(),
            (role, "") => format!("role:{role}"),
            ("", _) => "name:{{target_name}}".into(),
            (role, _) => format!("role:{role};name:{{{{target_name}}}}"),
        }
    } else {
        match (action.target_role.trim(), action.target_name.trim()) {
            ("", "") => String::new(),
            (role, "") => format!("role:{role}"),
            ("", name) => format!("name:{name}"),
            (role, name) => format!("role:{role};name:{name}"),
        }
    };
    let description = if action.description.trim().is_empty() {
        let suffix = match (action.target_role.trim(), action.target_name.trim()) {
            ("", "") => String::new(),
            (role, "") => format!(" {role}"),
            (_, name) => format!(" {name}"),
        };
        format!("{}{}", action.action_kind, suffix)
    } else {
        action.description.clone()
    };
    PlaybookStep {
        description,
        action: ActionTemplate { action_kind: action.action_kind.clone(), params, target },
        expect: if action.expect_condition.trim().is_empty() {
            None
        } else {
            Some(ExpectTemplate {
                condition: action.expect_condition.clone(),
                timeout_ms: if action.expect_timeout_ms == 0 { 1_000 } else { action.expect_timeout_ms },
            })
        },
    }
}

fn validate_recorded_actions(actions: &[RecordedAction], field: &'static str) -> Result<(), PlaybookError> {
    if actions.iter().any(|action| action.action_kind.trim().is_empty()) {
        return Err(PlaybookError::InvalidDraft(field));
    }
    if actions.iter().any(|action| {
        action.target_name.contains("snap-")
            || action.target_name.to_ascii_lowercase().starts_with('e')
                && action.target_name.chars().skip(1).all(|ch| ch.is_ascii_digit())
                && action.target_name.len() > 1
    }) {
        return Err(PlaybookError::InvalidDraft("动作目标不能包含具体 snapshot/元素 ref，应使用符号选择器"));
    }
    Ok(())
}

/// 把示范动作序列泛化为 Playbook 草稿（不落库、不自动发布）。
pub fn generate_playbook_draft(input: &DemoPlaybookInput) -> Result<PlaybookDraft, PlaybookError> {
    if input.name.trim().is_empty() {
        return Err(PlaybookError::InvalidDraft("name 不能为空"));
    }
    if input.actions.is_empty() {
        return Err(PlaybookError::InvalidDraft("至少需要一个示范动作"));
    }
    if input.success_checks.is_empty() {
        return Err(PlaybookError::InvalidDraft("至少需要一个成功校验"));
    }
    validate_recorded_actions(&input.actions, "示范动作的 action_kind 不能为空或包含快照 ref")?;
    validate_recorded_actions(&input.rollback_actions, "回滚动作的 action_kind 不能为空或包含快照 ref")?;
    let steps: Vec<PlaybookStep> =
        input.actions.iter().map(|action| generalize_action(input, action)).collect();
    let rollback_steps: Vec<PlaybookStep> =
        input.rollback_actions.iter().map(|action| generalize_action(input, action)).collect();
    Ok(PlaybookDraft {
        name: input.name.clone(),
        description: input.description.clone(),
        applicable_os: input.applicable_os.clone(),
        applicable_apps: input.applicable_apps.clone(),
        symptoms: input.symptoms.clone(),
        visibility: input.visibility.clone(),
        steps,
        rollback_steps,
        success_checks: input.success_checks.clone(),
    })
}

impl PlaybookStore {
    /// 导入示范生成 Playbook 草稿；状态为 Draft，需人工审核后调用 `publish`。
    pub fn import_demo_playbook(
        &mut self,
        playbook_id: &str,
        input: &DemoPlaybookInput,
        now_ms: i64,
    ) -> Result<crate::Playbook, PlaybookError> {
        let draft = generate_playbook_draft(input)?;
        self.create_playbook(playbook_id, draft, now_ms)
    }
}

/// 判断生成的步骤是否仍引用显式元素 ref 或快照 ID（用于人工审核前的检查）。
pub fn draft_contains_concrete_refs(draft: &PlaybookDraft) -> bool {
    draft
        .steps
        .iter()
        .chain(draft.rollback_steps.iter())
        .any(|step| step.action.target.contains("snap-") || step.action.target.starts_with("ref:"))
        || draft.steps.iter().chain(draft.rollback_steps.iter()).any(|step| {
            step.action.params.values().any(|value| {
                value.contains("snap-")
                    || (value.starts_with('e') && value.chars().skip(1).all(|ch| ch.is_ascii_digit()))
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(kind: &str, role: &str, name: &str, params: &[(&str, &str)]) -> RecordedAction {
        RecordedAction {
            description: String::new(),
            action_kind: kind.into(),
            target_role: role.into(),
            target_name: name.into(),
            params: params.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect(),
            expect_condition: "text_visible".into(),
            expect_timeout_ms: 500,
        }
    }

    fn input() -> DemoPlaybookInput {
        DemoPlaybookInput {
            name: "打开并保存文档".into(),
            description: "人工示范打开菜单并保存".into(),
            applicable_os: vec!["macos".into()],
            applicable_apps: vec!["TextEdit".into()],
            symptoms: vec!["文档保存失败".into()],
            visibility: Visibility::Organization { org_id: "org-1".into() },
            parameters: vec!["text".into(), "target_name".into()],
            actions: vec![
                action("click", "button", "保存", &[("text", "合同.txt")]),
                action("type_text", "textbox", "正文", &[("text", "最终内容")]),
            ],
            rollback_actions: vec![action("click", "button", "撤销", &[])],
            success_checks: vec!["文档已保存".into()],
        }
    }

    #[test]
    fn demo_actions_are_generalized_with_placeholders() {
        let draft = generate_playbook_draft(&input()).expect("生成失败");
        assert_eq!(draft.steps.len(), 2);
        assert_eq!(draft.rollback_steps.len(), 1);
        assert_eq!(draft.steps[0].action.params["text"], "{{text}}");
        assert_eq!(draft.steps[0].action.target, "role:button;name:{{target_name}}");
        assert_eq!(draft.steps[1].action.target, "role:textbox;name:{{target_name}}");
        assert_eq!(draft.steps[0].expect.as_ref().unwrap().timeout_ms, 500);
        assert_eq!(draft.success_checks, vec!["文档已保存"]);
        assert!(!draft_contains_concrete_refs(&draft));
    }

    #[test]
    fn draft_is_imported_as_draft_and_requires_publish() {
        let mut store = PlaybookStore::new();
        let playbook = store.import_demo_playbook("pb-demo", &input(), 1_000).expect("导入失败");
        assert_eq!(playbook.status, crate::PlaybookStatus::Draft);
        assert_eq!(playbook.version, 1);
        assert_eq!(playbook.steps.len(), 2);
        assert_eq!(store.get_playbook("pb-demo").unwrap().status, crate::PlaybookStatus::Draft);
        store.publish("pb-demo", 1_100).expect("发布失败");
        let context = crate::SearchContext { user_id: "u".into(), org_id: Some("org-1".into()) };
        assert_eq!(store.search("文档保存失败", &context, 1)[0].playbook_id, "pb-demo");
    }

    #[test]
    fn invalid_demos_are_rejected() {
        let mut empty = input();
        empty.actions.clear();
        assert!(matches!(generate_playbook_draft(&empty), Err(PlaybookError::InvalidDraft(_))));
        let mut no_checks = input();
        no_checks.success_checks.clear();
        assert!(matches!(generate_playbook_draft(&no_checks), Err(PlaybookError::InvalidDraft(_))));
        let mut concrete_ref = input();
        concrete_ref.actions[0].target_name = "e12".into();
        assert!(matches!(generate_playbook_draft(&concrete_ref), Err(PlaybookError::InvalidDraft(_))));
    }

    #[test]
    fn concrete_ref_check_detects_refs() {
        let mut draft = generate_playbook_draft(&input()).expect("生成失败");
        draft.steps[0].action.target = "ref:e12".into();
        assert!(draft_contains_concrete_refs(&draft));
    }
}
