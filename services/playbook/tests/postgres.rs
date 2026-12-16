//! Postgres + pgvector 集成测试（P7-1）：需设置 TZ_TEST_POSTGRES_URL 指向启用了 pgvector 的数据库；
//! 未设置时跳过，以便无 Docker 的环境仍可运行单元测试。

use std::collections::HashMap;
use tz_playbook::{
    ActionTemplate, ExpectTemplate, PlaybookDraft, PlaybookStatus, PlaybookStep, PostgresPlaybookStore,
    SearchContext, Visibility,
};

fn step(description: &str) -> PlaybookStep {
    PlaybookStep {
        description: description.into(),
        action: ActionTemplate {
            action_kind: "click".into(),
            params: HashMap::new(),
            target: "role:button;name:确定".into(),
        },
        expect: Some(ExpectTemplate { condition: "text_visible".into(), timeout_ms: 1000 }),
    }
}

fn draft(name: &str, symptom: &str) -> PlaybookDraft {
    PlaybookDraft {
        name: name.into(),
        description: "Postgres 持久化测试".into(),
        applicable_os: vec!["macos".into()],
        applicable_apps: Vec::new(),
        symptoms: vec![symptom.into()],
        visibility: Visibility::Organization { org_id: "org-pg-test".into() },
        steps: vec![step("打开设置"), step("执行修复")],
        rollback_steps: vec![step("回滚设置")],
        success_checks: vec!["问题已恢复".into()],
    }
}

#[test]
fn postgres_playbook_crud_publish_and_pgvector_search() {
    let Ok(url) = std::env::var("TZ_TEST_POSTGRES_URL") else {
        eprintln!("跳过 Postgres Playbook 集成测试：未设置 TZ_TEST_POSTGRES_URL");
        return;
    };
    let mut store = PostgresPlaybookStore::connect(&url).expect("连接 Postgres 失败");
    store.migrate().expect("执行迁移失败");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let id = format!("pg-test-{stamp}");
    let created = store
        .create_playbook(&id, draft("Postgres 打印机修复", "打印机脱机无法打印"), 1_000)
        .expect("创建失败");
    assert_eq!(created.version, 1);
    assert_eq!(created.status, PlaybookStatus::Draft);
    let context = SearchContext { user_id: "user-pg".into(), org_id: Some("org-pg-test".into()) };
    assert!(store.search("打印机脱机", &context, 3).expect("检索失败").is_empty(), "Draft 不应被检索");
    store.publish(&id, 1_100).expect("发布失败");
    let hits = store.search("打印机脱机", &context, 3).expect("检索失败");
    assert_eq!(hits[0].playbook_id, id);
    assert!(hits[0].score > 0.2, "pgvector 相似度异常: {}", hits[0].score);
    let other_org = SearchContext { user_id: "user-x".into(), org_id: Some("org-other".into()) };
    assert!(store.search("打印机脱机", &other_org, 3).expect("检索失败").is_empty());

    let updated =
        store.update_playbook(&id, draft("Postgres 打印机修复 v2", "打印机离线"), 1_200).expect("更新失败");
    assert_eq!(updated.version, 2);
    assert_eq!(updated.status, PlaybookStatus::Draft);
    assert!(store.search("打印机离线", &context, 3).expect("检索失败").is_empty());
    store.publish(&id, 1_300).expect("再次发布失败");
    assert!(store.list_playbooks().expect("列表失败").iter().any(|item| item.playbook_id == id));
    let deleted = store.delete_playbook(&id).expect("删除失败");
    assert_eq!(deleted.playbook_id, id);
    assert!(store.get_playbook(&id).expect("查询失败").is_none());
}
