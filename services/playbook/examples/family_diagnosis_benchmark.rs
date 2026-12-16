//! P6-2 家庭问题先诊断基准：60 个合成家庭常见问题，50 个 Playbook 覆盖（40 成功/10 失败）、
//! 10 个未覆盖；统计 AI 独立解决率与诊断摘要结构完整性（摘要质量仍需人工评分）。
//! 用法：`cargo run --release -p tz-playbook --example family_diagnosis_benchmark`

use std::collections::HashMap;
use tz_playbook::{
    diagnose_family_problem, summary_is_complete, ActionTemplate, ExpectTemplate, PlaybookDraft,
    PlaybookStep, PlaybookStore, SearchContext, StepExecutor, Visibility,
};

struct SimExecutor {
    should_fail: bool,
    failed_once: bool,
    executed: usize,
}

impl StepExecutor for SimExecutor {
    fn dry_run(&mut self, _step: &PlaybookStep) -> Result<(), String> {
        Ok(())
    }
    fn execute(&mut self, _step: &PlaybookStep) -> Result<(), String> {
        self.executed += 1;
        if self.should_fail && !self.failed_once && self.executed >= 2 {
            self.failed_once = true;
            Err("模拟权限被关闭".into())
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
        action: ActionTemplate { action_kind: "click".into(), params: HashMap::new(), target: "e1".into() },
        expect: Some(ExpectTemplate { condition: "text_visible".into(), timeout_ms: 1000 }),
    }
}

fn main() {
    let playbook_dataset: serde_json::Value =
        serde_json::from_str(include_str!("../../../bench/playbook/dataset.json"))
            .expect("Playbook 数据集格式错误");
    let family_dataset: serde_json::Value =
        serde_json::from_str(include_str!("../../../bench/family/dataset.json"))
            .expect("家庭问题数据集格式错误");
    let playbooks = playbook_dataset["playbooks"].as_array().expect("缺少 playbooks");
    let cases = family_dataset["cases"].as_array().expect("缺少 cases");
    let mut store = PlaybookStore::new();
    for playbook in playbooks {
        let id = playbook["id"].as_str().expect("缺少 Playbook id");
        let symptoms: Vec<String> = playbook["symptoms"]
            .as_array()
            .map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let draft = PlaybookDraft {
            name: playbook["name"].as_str().unwrap_or(id).to_owned(),
            description: playbook["description"].as_str().unwrap_or("").to_owned(),
            applicable_os: vec!["macos".into(), "windows11".into()],
            applicable_apps: Vec::new(),
            symptoms,
            visibility: Visibility::Organization { org_id: "family-1".into() },
            steps: vec![step("检查权限"), step("执行修复")],
            rollback_steps: vec![step("恢复权限"), step("恢复配置")],
            success_checks: vec!["问题已恢复".into()],
        };
        store.create_playbook(id, draft, 1_000).expect("创建夹具失败");
        store.publish(id, 1_100).expect("发布夹具失败");
    }
    let context = SearchContext { user_id: "parent".into(), org_id: Some("family-1".into()) };
    let mut solved = 0usize;
    let mut summaries = 0usize;
    let mut complete_summaries = 0usize;
    let mut uncovered_solved = 0usize;
    for case in cases {
        let problem = case["problem"].as_str().expect("缺少问题文本");
        let simulate = case["simulate"].as_str().unwrap_or("uncovered");
        let expected = case["expected_playbook_id"].as_str();
        let mut executor =
            SimExecutor { should_fail: simulate == "failure", failed_once: false, executed: 0 };
        let result = diagnose_family_problem(&mut store, problem, &context, &mut executor, 2_000)
            .expect("家庭诊断调用失败");
        if result.solved {
            solved += 1;
            if expected.is_none() {
                uncovered_solved += 1;
            }
        } else {
            summaries += 1;
            if summary_is_complete(&result.summary) {
                complete_summaries += 1;
            }
        }
    }
    let total = cases.len();
    let solve_rate = solved as f64 / total.max(1) as f64;
    let summary_rate = complete_summaries as f64 / summaries.max(1) as f64;
    let solve_ok = total >= 50 && solve_rate >= 0.50 && uncovered_solved == 0;
    let summary_ok = summaries > 0 && complete_summaries == summaries;
    println!(
        "{{\"metric_id\":\"P6-2-solve\",\"name\":\"家庭常见问题 AI 独立解决率（合成执行器）\",\"unit\":\"ratio\",\"target\":\">=0.50\",\"value\":{solve_rate:.4},\"samples\":{total},\"solved\":{solved},\"summaries\":{summaries},\"uncovered_solved\":{uncovered_solved},\"pass\":{solve_ok}}}"
    );
    println!(
        "{{\"metric_id\":\"P6-2-summary-structure\",\"name\":\"诊断摘要结构完整率\",\"unit\":\"ratio\",\"target\":\"1.0\",\"value\":{summary_rate:.4},\"samples\":{summaries},\"pass\":{summary_ok}}}"
    );
    if !(solve_ok && summary_ok) {
        std::process::exit(1);
    }
}
