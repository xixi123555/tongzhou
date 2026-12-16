//! P7-2 Playbook 生成基准：把 20 个示范动作序列泛化为参数化 Playbook 草稿，导入 Store 并模拟
//! 人工审核发布。回放成功率需要干净 VM，尚不能在本机测量。
//! 用法：`cargo run --release -p tz-playbook --example generation_benchmark`

use tz_playbook::{draft_contains_concrete_refs, generate_playbook_draft, DemoPlaybookInput, PlaybookStore};

fn main() {
    let dataset: serde_json::Value =
        serde_json::from_str(include_str!("../../../bench/generation/dataset.json")).expect("数据集格式错误");
    let demos = dataset["demos"].as_array().expect("缺少 demos");
    let mut store = PlaybookStore::new();
    let mut generated = 0usize;
    let mut imported = 0usize;
    let mut published = 0usize;
    for demo in demos {
        let id = demo["id"].as_str().expect("缺少 id");
        let input: DemoPlaybookInput =
            serde_json::from_value(demo["input"].clone()).expect("示范输入格式错误");
        let draft = generate_playbook_draft(&input).expect("生成草稿失败");
        let refs_ok = !draft_contains_concrete_refs(&draft);
        let steps_ok = draft.steps.len() == input.actions.len()
            && draft.rollback_steps.len() == input.rollback_actions.len()
            && draft
                .steps
                .iter()
                .all(|step| step.action.target.contains("{{target_name}}") || step.action.target.is_empty());
        if refs_ok && steps_ok {
            generated += 1;
        }
        if store.import_demo_playbook(id, &input, 1_000).is_ok() {
            imported += 1;
            if store.publish(id, 1_100).is_ok() {
                published += 1;
            }
        }
    }
    let total = demos.len();
    let generated_rate = generated as f64 / total.max(1) as f64;
    let imported_rate = imported as f64 / total.max(1) as f64;
    let published_rate = published as f64 / total.max(1) as f64;
    let pass = total >= 20 && generated == total && imported == total && published == total;
    println!(
        "{{\"metric_id\":\"P7-2-drafts\",\"name\":\"示范生成有效 Playbook 草稿率\",\"unit\":\"ratio\",\"target\":\"1.0\",\"value\":{generated_rate:.4},\"samples\":{total},\"pass\":{pass}}}"
    );
    println!(
        "{{\"metric_id\":\"P7-2-imported\",\"name\":\"示范生成 Playbook 导入并发布率（模拟人工审核）\",\"unit\":\"ratio\",\"target\":\"1.0\",\"value\":{imported_rate:.4},\"published\":{published_rate:.4},\"samples\":{total},\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
