//! Playbook 症状检索基准（P7-1）：在 bench/playbook/dataset.json 的 100 条标注查询上
//! 评估 Top-3 命中率（目标 ≥90%），输出 9.6 格式指标。
//! 用法：`cargo run --release -p tz-playbook --example retrieval_benchmark`

use std::collections::HashMap;
use tz_playbook::{
    ActionTemplate, ExpectTemplate, PlaybookDraft, PlaybookStep, PlaybookStore, SearchContext, Visibility,
};

fn main() {
    let dataset: serde_json::Value =
        serde_json::from_str(include_str!("../../../bench/playbook/dataset.json")).expect("数据集格式错误");
    let playbooks = dataset["playbooks"].as_array().expect("缺少 playbooks");
    let queries = dataset["queries"].as_array().expect("缺少 queries");
    let mut store = PlaybookStore::new();
    for entry in playbooks {
        let id = entry["id"].as_str().expect("缺少 id");
        let name = entry["name"].as_str().unwrap_or(id);
        let symptoms: Vec<String> = entry["symptoms"]
            .as_array()
            .map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let apps: Vec<String> = entry["apps"]
            .as_array()
            .map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let draft = PlaybookDraft {
            name: name.to_owned(),
            description: entry["description"].as_str().unwrap_or("").to_owned(),
            applicable_os: vec!["windows11".into()],
            applicable_apps: apps,
            symptoms,
            visibility: Visibility::Organization { org_id: "org-1".into() },
            steps: vec![PlaybookStep {
                description: "执行检查步骤".into(),
                action: ActionTemplate {
                    action_kind: "observe".into(),
                    params: HashMap::new(),
                    target: String::new(),
                },
                expect: Some(ExpectTemplate { condition: "text_visible".into(), timeout_ms: 1000 }),
            }],
            rollback_steps: Vec::new(),
            success_checks: vec!["问题已恢复".into()],
        };
        store.create_playbook(id, draft, 1_000).expect("创建夹具失败");
        store.publish(id, 1_100).expect("发布夹具失败");
    }
    let context = SearchContext { user_id: "user-1".into(), org_id: Some("org-1".into()) };
    let mut top3_hits = 0usize;
    let mut top1_hits = 0usize;
    for query in queries {
        let text = query["query"].as_str().expect("查询文本缺失");
        let expected = query["expected_id"].as_str().expect("期望 Playbook 缺失");
        let results = store.search(text, &context, 3);
        if results.iter().any(|hit| hit.playbook_id == expected) {
            top3_hits += 1;
        }
        if results.first().is_some_and(|hit| hit.playbook_id == expected) {
            top1_hits += 1;
        }
    }
    let samples = queries.len();
    let top3 = top3_hits as f64 / samples.max(1) as f64;
    let top1 = top1_hits as f64 / samples.max(1) as f64;
    let pass = samples >= 100 && top3 >= 0.90;
    println!(
        "{{\"metric_id\":\"P7-1\",\"name\":\"Playbook 症状检索 Top-3 命中率\",\"unit\":\"ratio\",\"target\":\">=0.90\",\"value\":{top3:.4},\"top1\":{top1:.4},\"samples\":{samples},\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
