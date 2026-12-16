//! 任务编排 REST API（P5-1/P5-3）：用户任务列表/创建/查询/取消；消息使用 `tz.task.v1` proto JSON。
//!
//! 与 gRPC 等价端点后续补充；当前为进程内存储（持久化见 B-6），CORS 为本地开发全开。

use crate::{CreateTask, OrchestratorError, TaskOrchestrator};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use prost::Message;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tower_http::cors::CorsLayer;
use tz_types::protojson::{json_to_message, message_to_json};
use tz_types::tz::task::v1::{
    CancelTaskResponse, CreateTaskRequest, CreateTaskResponse, GetTaskReplayResponse, GetTaskResponse,
    ListTasksResponse, PutTaskReplayRequest, TaskReplay,
};

#[derive(Clone)]
struct ApiState {
    orchestrator: Arc<Mutex<TaskOrchestrator>>,
    replays: Arc<Mutex<HashMap<String, TaskReplay>>>,
}

struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad_request(error: impl ToString) -> Self {
        Self { status: StatusCode::BAD_REQUEST, message: error.to_string() }
    }
    fn not_found(error: impl ToString) -> Self {
        Self { status: StatusCode::NOT_FOUND, message: error.to_string() }
    }
    fn conflict(error: impl ToString) -> Self {
        Self { status: StatusCode::CONFLICT, message: error.to_string() }
    }
    fn internal(error: impl ToString) -> Self {
        Self { status: StatusCode::INTERNAL_SERVER_ERROR, message: error.to_string() }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

fn map_orchestrator_error(error: OrchestratorError) -> ApiError {
    match error {
        OrchestratorError::NotFound(_) => ApiError::not_found(error),
        OrchestratorError::DuplicateId(_) | OrchestratorError::InvalidTransition { .. } => {
            ApiError::conflict(error)
        }
        OrchestratorError::InvalidArgument(_) => ApiError::bad_request(error),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn encode<M: Message>(full_name: &str, message: &M) -> Result<Json<Value>, ApiError> {
    message_to_json(full_name, message).map(Json).map_err(ApiError::internal)
}

fn decode<M: Message + Default>(full_name: &str, value: Value) -> Result<M, ApiError> {
    // 这里解析时只做结构转换；数值/必填校验由编排器完成。
    json_to_message(full_name, value).map_err(ApiError::bad_request)
}

pub fn http_router(orchestrator: TaskOrchestrator) -> Router {
    let state = ApiState {
        orchestrator: Arc::new(Mutex::new(orchestrator)),
        replays: Arc::new(Mutex::new(HashMap::new())),
    };
    Router::new()
        .route("/healthz", get(healthz))
        .route("/v1/tasks", get(list_tasks).post(create_task))
        .route("/v1/tasks/{task_id}", get(get_task))
        .route("/v1/tasks/{task_id}/cancel", post(cancel_task))
        .route("/v1/tasks/{task_id}/replay", get(get_task_replay).post(put_task_replay))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn healthz() -> Json<Value> {
    Json(json!({ "status": "ok", "service": crate::SERVICE_NAME }))
}

async fn list_tasks(State(state): State<ApiState>) -> Result<Response, ApiError> {
    let orchestrator = state.orchestrator.lock().map_err(|_| ApiError::internal("编排器状态锁中毒"))?;
    let tasks = orchestrator.tasks().into_iter().cloned().collect();
    drop(orchestrator);
    let response = ListTasksResponse { tasks };
    encode("tz.task.v1.ListTasksResponse", &response).map(IntoResponse::into_response)
}

async fn create_task(State(state): State<ApiState>, Json(body): Json<Value>) -> Result<Response, ApiError> {
    let request: CreateTaskRequest = decode("tz.task.v1.CreateTaskRequest", body)?;
    let now = now_ms();
    let task_id = if request.task_id.trim().is_empty() { format!("task-{now}") } else { request.task_id };
    let deadline_ts_ms =
        if request.deadline_ts_ms <= 0 { now + 24 * 60 * 60 * 1000 } else { request.deadline_ts_ms };
    let create = CreateTask {
        task_id,
        host_device_id: request.host_device_id,
        instruction: request.instruction,
        grant_id: request.grant_id,
        deadline_ts_ms,
    };
    let task = {
        let mut orchestrator =
            state.orchestrator.lock().map_err(|_| ApiError::internal("编排器状态锁中毒"))?;
        orchestrator.create_task(create, now).map_err(map_orchestrator_error)?
    };
    let response = CreateTaskResponse { task: Some(task) };
    encode("tz.task.v1.CreateTaskResponse", &response).map(IntoResponse::into_response)
}

async fn get_task(State(state): State<ApiState>, Path(task_id): Path<String>) -> Result<Response, ApiError> {
    let task = {
        let orchestrator = state.orchestrator.lock().map_err(|_| ApiError::internal("编排器状态锁中毒"))?;
        orchestrator.task(&task_id).cloned()
    };
    let Some(task) = task else {
        return Err(ApiError::not_found(format!("任务不存在：{task_id}")));
    };
    let response = GetTaskResponse { task: Some(task) };
    encode("tz.task.v1.GetTaskResponse", &response).map(IntoResponse::into_response)
}

async fn get_task_replay(
    State(state): State<ApiState>,
    Path(task_id): Path<String>,
) -> Result<Response, ApiError> {
    let replay =
        state.replays.lock().map_err(|_| ApiError::internal("回放存储锁中毒"))?.get(&task_id).cloned();
    let Some(replay) = replay else {
        return Err(ApiError::not_found(format!("任务回放不存在：{task_id}")));
    };
    encode("tz.task.v1.GetTaskReplayResponse", &GetTaskReplayResponse { replay: Some(replay) })
        .map(IntoResponse::into_response)
}

async fn put_task_replay(
    State(state): State<ApiState>,
    Path(task_id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let mut request: PutTaskReplayRequest = decode("tz.task.v1.PutTaskReplayRequest", body)?;
    if !request.task_id.is_empty() && request.task_id != task_id {
        return Err(ApiError::bad_request("路径与任务 ID 不一致"));
    }
    request.task_id = task_id.clone();
    {
        let orchestrator = state.orchestrator.lock().map_err(|_| ApiError::internal("编排器状态锁中毒"))?;
        if orchestrator.task(&task_id).is_none() {
            return Err(ApiError::not_found(format!("任务不存在：{task_id}")));
        }
    }
    let replay = request.replay.ok_or_else(|| ApiError::bad_request("缺少 replay"))?;
    if replay.steps.is_empty() {
        return Err(ApiError::bad_request("回放至少需要一个步骤"));
    }
    state
        .replays
        .lock()
        .map_err(|_| ApiError::internal("回放存储锁中毒"))?
        .insert(task_id.clone(), replay.clone());
    encode("tz.task.v1.GetTaskReplayResponse", &GetTaskReplayResponse { replay: Some(replay) })
        .map(IntoResponse::into_response)
}

async fn cancel_task(
    State(state): State<ApiState>,
    Path(task_id): Path<String>,
) -> Result<Response, ApiError> {
    let task = {
        let mut orchestrator =
            state.orchestrator.lock().map_err(|_| ApiError::internal("编排器状态锁中毒"))?;
        orchestrator.cancel(&task_id, now_ms()).map_err(map_orchestrator_error)?;
        orchestrator
            .task(&task_id)
            .cloned()
            .ok_or_else(|| ApiError::not_found(format!("任务不存在：{task_id}")))?
    };
    let response = CancelTaskResponse { task: Some(task) };
    encode("tz.task.v1.CancelTaskResponse", &response).map(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn spawn() -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
        let address = listener.local_addr().expect("地址缺失");
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, http_router(TaskOrchestrator::default())).await;
        });
        (format!("http://{address}"), handle)
    }

    #[tokio::test]
    async fn task_api_creates_lists_gets_and_cancels() {
        let (base, server) = spawn().await;
        let client = reqwest::Client::new();
        let health = client.get(format!("{base}/healthz")).send().await.expect("请求失败");
        assert_eq!(health.status(), 200);

        let created = client
            .post(format!("{base}/v1/tasks"))
            .json(&json!({"hostDeviceId":"dev-1","instruction":"修复打印机"}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(created.status(), 200);
        let body: Value = created.json().await.expect("解析失败");
        let task = &body["task"];
        let task_id = task["taskId"].as_str().expect("缺少 taskId").to_owned();
        assert_eq!(task["status"], "TASK_STATUS_QUEUED");
        assert_eq!(task["instruction"], "修复打印机");

        let list = client.get(format!("{base}/v1/tasks")).send().await.expect("请求失败");
        assert_eq!(list.status(), 200);
        let list: Value = list.json().await.expect("解析失败");
        assert_eq!(list["tasks"].as_array().unwrap().len(), 1);

        let fetched = client.get(format!("{base}/v1/tasks/{task_id}")).send().await.expect("请求失败");
        assert_eq!(fetched.status(), 200);
        let fetched: Value = fetched.json().await.expect("解析失败");
        assert_eq!(fetched["task"]["taskId"], task_id);

        let cancelled =
            client.post(format!("{base}/v1/tasks/{task_id}/cancel")).send().await.expect("请求失败");
        assert_eq!(cancelled.status(), 200);
        let cancelled: Value = cancelled.json().await.expect("解析失败");
        assert_eq!(cancelled["task"]["status"], "TASK_STATUS_CANCELLED");

        let again = client.post(format!("{base}/v1/tasks/{task_id}/cancel")).send().await.expect("请求失败");
        assert_eq!(again.status(), 409);
        let missing = client.get(format!("{base}/v1/tasks/missing")).send().await.expect("请求失败");
        assert_eq!(missing.status(), 404);
        let invalid = client
            .post(format!("{base}/v1/tasks"))
            .json(&json!({"hostDeviceId":"dev-1","instruction":""}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(invalid.status(), 400);
        server.abort();
    }

    #[tokio::test]
    async fn replay_upload_get_and_not_found() {
        let (base, _server) = spawn().await;
        let client = reqwest::Client::new();
        let created = client
            .post(format!("{base}/v1/tasks"))
            .json(&json!({"hostDeviceId":"dev-1","instruction":"修复打印机"}))
            .send()
            .await
            .expect("请求失败")
            .json::<Value>()
            .await
            .expect("解析失败");
        let task_id = created["task"]["taskId"].as_str().expect("缺少 taskId").to_owned();
        let missing = client.get(format!("{base}/v1/tasks/{task_id}/replay")).send().await.expect("请求失败");
        assert_eq!(missing.status(), 404);
        let payload = json!({
            "taskId": task_id,
            "replay": {
                "taskTitle": "修复打印机",
                "totalDurationSec": 42.5,
                "auditValid": true,
                "steps": [{
                    "id": "step-1",
                    "atSec": 1.5,
                    "intent": "点击设置",
                    "screenshotUrl": "data:image/png;base64,iVBORw0KGgo=",
                    "auditRecordId": "aud-1",
                    "auditRecordSummary": "ALLOW"
                }]
            }
        });
        let uploaded = client
            .post(format!("{base}/v1/tasks/{task_id}/replay"))
            .json(&payload)
            .send()
            .await
            .expect("请求失败");
        assert_eq!(uploaded.status(), 200);
        let fetched = client
            .get(format!("{base}/v1/tasks/{task_id}/replay"))
            .send()
            .await
            .expect("请求失败")
            .json::<Value>()
            .await
            .expect("解析失败");
        assert_eq!(fetched["replay"]["taskTitle"], "修复打印机");
        assert_eq!(fetched["replay"]["steps"][0]["intent"], "点击设置");
        let empty_steps = client
            .post(format!("{base}/v1/tasks/{task_id}/replay"))
            .json(&json!({"replay":{"taskTitle":"空","steps":[]}}))
            .send()
            .await
            .expect("请求失败");
        assert_eq!(empty_steps.status(), 400);
    }
}
