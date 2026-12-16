//! 回放上传客户端测试：本地伪编排器验证 TaskReplay 被写入 `/v1/tasks/{id}/replay`。

use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tz_recorder::{
    storyboard_to_task_replay, upload_task_replay, RecordingEventKind, Storyboard, StoryboardStep,
};

#[derive(Clone, Default)]
struct MockState {
    received: Arc<Mutex<Option<Value>>>,
}

async fn put_replay(
    State(state): State<MockState>,
    Path(task_id): Path<String>,
    Json(body): Json<Value>,
) -> Json<Value> {
    *state.received.lock().unwrap() = Some(json!({"taskId": task_id, "body": body}));
    Json(json!({"replay": body.get("replay").cloned().unwrap_or(Value::Null)}))
}

#[test]
fn upload_task_replay_sends_proto_json_to_orchestrator() {
    let state = MockState::default();
    let router =
        Router::new().route("/v1/tasks/{task_id}/replay", post(put_replay)).with_state(state.clone());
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
    let storyboard = Storyboard {
        session_id: "s-1".into(),
        started_ts_ms: 1_000,
        ended_ts_ms: Some(61_000),
        total_duration_ms: 45_000,
        steps: vec![StoryboardStep {
            index: 1,
            ts_ms: 3_000,
            duration_ms: 22_500,
            kind: RecordingEventKind::Action,
            intent: "点击设置".into(),
            actor: "ai".into(),
            audit_record_id: "aud-1".into(),
            keyframe_sha256: String::new(),
        }],
    };
    let replay = storyboard_to_task_replay(&storyboard, "修复打印机", true);
    upload_task_replay(&format!("http://{address}"), "task-1", &replay).expect("上传失败");
    let received = state.received.lock().unwrap().clone().expect("未收到请求");
    assert_eq!(received["taskId"], "task-1");
    assert_eq!(received["body"]["taskId"], "task-1");
    assert_eq!(received["body"]["replay"]["taskTitle"], "修复打印机");
    assert_eq!(received["body"]["replay"]["steps"][0]["intent"], "点击设置");
    assert_eq!(received["body"]["replay"]["steps"][0]["atSec"], 2.0);
}
