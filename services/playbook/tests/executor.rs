//! P7-3 GatewayStepExecutor 集成测试：用本地伪网关验证 dry_run/execute/回滚/成功校验与动作映射。

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tz_playbook::{
    ActionTemplate, ExpectTemplate, GatewayStepExecutor, PlaybookDraft, PlaybookStatus, PlaybookStep,
    PlaybookStore, RepairStatus, Visibility,
};

#[derive(Clone, Default)]
struct MockState {
    acts: Arc<Mutex<Vec<Value>>>,
    observes: Arc<Mutex<usize>>,
}

async fn act(State(state): State<MockState>, Json(body): Json<Value>) -> Json<Value> {
    state.acts.lock().unwrap().push(body.clone());
    let intent = body["intent"].as_str().unwrap_or_default();
    let dry_run = body["dryRun"] == true;
    let status = if intent.contains("失败") && !dry_run { "ACT_STATUS_DENIED" } else { "ACT_STATUS_OK" };
    Json(json!({"result": {"status": status, "message": intent}}))
}

async fn observe(State(state): State<MockState>, Json(_body): Json<Value>) -> Json<Value> {
    *state.observes.lock().unwrap() += 1;
    Json(
        json!({"observation": {"snapshotId": "snap-mock", "compactText": "[window w1 \"打印机\" focused]\n打印机已就绪"}}),
    )
}

fn start_gateway() -> (String, MockState) {
    let state = MockState::default();
    let router = Router::new()
        .route("/v1/act", post(act))
        .route("/v1/observe", post(observe))
        .with_state(state.clone());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("运行时失败");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
            let address = listener.local_addr().expect("缺少地址");
            sender.send(address).expect("发送地址失败");
            let _ = axum::serve(listener, router).await;
        });
    });
    let address = receiver.recv().expect("接收地址失败");
    (format!("http://{address}"), state)
}

fn step(description: &str, action_kind: &str, target: &str, params: &[(&str, &str)]) -> PlaybookStep {
    PlaybookStep {
        description: description.into(),
        action: ActionTemplate {
            action_kind: action_kind.into(),
            params: params.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect(),
            target: target.into(),
        },
        expect: Some(ExpectTemplate { condition: "text_visible".into(), timeout_ms: 1000 }),
    }
}

fn draft(name: &str, steps: Vec<PlaybookStep>, rollback: Vec<PlaybookStep>) -> PlaybookDraft {
    PlaybookDraft {
        name: name.into(),
        description: "P7-3 执行器测试".into(),
        applicable_os: vec!["macos".into()],
        applicable_apps: Vec::new(),
        symptoms: vec!["打印机无法打印".into()],
        visibility: Visibility::Organization { org_id: "org-p7-3".into() },
        steps,
        rollback_steps: rollback,
        success_checks: vec!["打印机已就绪".into()],
    }
}

#[test]
fn gateway_executor_repairs_and_rolls_back() {
    let (base_url, state) = start_gateway();
    let mut executor =
        GatewayStepExecutor::new(base_url, "test-token", "session-exec").expect("创建执行器失败");
    let mut store = PlaybookStore::new();
    let steps = vec![
        step("打开设置", "click", "role:button;name:确定", &[]),
        step("输入修复参数", "type_text", "role:textbox;name:名称", &[("text", "ready")]),
    ];
    let rollback = vec![
        step("关闭设置", "click", "role:button;name:取消", &[]),
        step("清空参数", "type_text", "role:textbox;name:名称", &[("text", ""), ("clear_first", "true")]),
    ];
    store
        .create_playbook("pb-exec", draft("打印机修复", steps.clone(), rollback.clone()), 100)
        .expect("创建失败");
    store.publish("pb-exec", 110).expect("发布失败");
    let outcome = store.auto_repair("pb-exec", &mut executor, 120).expect("修复失败");
    assert_eq!(outcome.status, RepairStatus::Repaired, "修复应成功: {outcome:?}");
    assert_eq!(outcome.executed_steps, 2);
    let acts = state.acts.lock().unwrap().clone();
    assert_eq!(acts.len(), 4, "两次 dry_run + 两次 execute");
    assert_eq!(acts[0]["intent"], "打开设置");
    assert_eq!(acts[0]["dryRun"], true);
    assert_eq!(acts[0]["action"]["click"]["target"]["query"]["name"], "确定");
    assert!(acts[2].get("dryRun").is_none() || acts[2]["dryRun"] == false);
    assert_eq!(acts[3]["action"]["typeText"]["text"], "ready");
    assert_eq!(*state.observes.lock().unwrap(), 1);
    assert_eq!(store.stats("pb-exec").expect("缺少统计").runs, 1);

    let failing_steps = vec![
        step("打开设置", "click", "role:button;name:确定", &[]),
        step("失败步骤", "click", "role:button;name:确定", &[]),
    ];
    let rollback_steps = vec![
        step("回滚第一步", "click", "role:button;name:取消", &[]),
        step("回滚第二步", "click", "role:button;name:关闭", &[]),
    ];
    store
        .create_playbook("pb-exec-fail", draft("失败修复", failing_steps, rollback_steps), 200)
        .expect("创建失败");
    store.publish("pb-exec-fail", 210).expect("发布失败");
    let failed = store.auto_repair("pb-exec-fail", &mut executor, 220).expect("执行修复失败分支");
    assert_eq!(failed.status, RepairStatus::ExecutionFailedRolledBack);
    assert_eq!(failed.rolled_back_steps, 1);
    assert_eq!(failed.failed_step, Some(1));
    assert_eq!(store.get_playbook("pb-exec-fail").expect("缺少 Playbook").status, PlaybookStatus::Published);
}
