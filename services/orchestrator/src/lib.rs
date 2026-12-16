//! 异步任务编排（P5-1）：任务状态机与故障注入处理。
//!
//! 状态机：`QUEUED → RUNNING → (WAITING_APPROVAL | WAITING_HUMAN) → SUCCEEDED | FAILED | CANCELLED`。
//! 任何非终态任务都可以取消；终态不可再转换。`tick` 负责到期检查、设备上线后启动、
//! 审批超时拒绝与执行器心跳超时重试，保证故障场景下不会停留在 `RUNNING`。

/// 服务名，用于日志、指标与 trace。
pub const SERVICE_NAME: &str = "orchestrator";

use std::collections::HashMap;
use tz_types::tz::event::v1::TaskProgressEvent;
use tz_types::tz::task::v1::{Task, TaskStatus};

/// 编排器配置。
#[derive(Debug, Clone)]
pub struct OrchestratorConfig {
    /// 单个任务最多执行尝试次数（含首次）。
    pub max_attempts: u32,
    /// 审批超时默认值：5 分钟。
    pub approval_timeout_ms: i64,
    /// 执行器无心跳判定超时。
    pub heartbeat_timeout_ms: i64,
}

impl Default for OrchestratorConfig {
    fn default() -> Self {
        Self { max_attempts: 3, approval_timeout_ms: 5 * 60 * 1000, heartbeat_timeout_ms: 30 * 1000 }
    }
}

/// 创建任务请求。
#[derive(Debug, Clone)]
pub struct CreateTask {
    pub task_id: String,
    pub host_device_id: String,
    pub instruction: String,
    pub grant_id: String,
    pub deadline_ts_ms: i64,
}

/// 编排错误。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum OrchestratorError {
    #[error("任务不存在: {0}")]
    NotFound(String),
    #[error("任务 ID 已存在: {0}")]
    DuplicateId(String),
    #[error("任务 {task_id} 当前状态 {from:?} 不允许操作 {action}")]
    InvalidTransition { task_id: String, from: TaskStatus, action: &'static str },
    #[error("任务参数无效: {0}")]
    InvalidArgument(&'static str),
}

#[derive(Debug, Clone)]
struct TaskRecord {
    task: Task,
    max_attempts: u32,
    approval_id: Option<String>,
    approval_expires_ts_ms: Option<i64>,
    last_heartbeat_ts_ms: i64,
    handoff_reason: Option<String>,
}

/// 任务编排器（内存存储；持久化待 B-6）。
#[derive(Debug, Default)]
pub struct TaskOrchestrator {
    config: OrchestratorConfig,
    tasks: HashMap<String, TaskRecord>,
    /// 显式登记的设备在线状态；未登记设备按在线处理。
    devices: HashMap<String, bool>,
    events: Vec<TaskProgressEvent>,
}

fn status_name(status: TaskStatus) -> String {
    status.as_str_name().to_owned()
}

fn task_status(record: &TaskRecord) -> TaskStatus {
    TaskStatus::try_from(record.task.status).unwrap_or(TaskStatus::Unspecified)
}

fn is_terminal(status: TaskStatus) -> bool {
    matches!(status, TaskStatus::Succeeded | TaskStatus::Failed | TaskStatus::Cancelled)
}

impl TaskOrchestrator {
    pub fn new(config: OrchestratorConfig) -> Self {
        Self { config, ..Self::default() }
    }

    pub fn config(&self) -> &OrchestratorConfig {
        &self.config
    }

    /// 创建任务（初始状态 QUEUED）。`task_id` 不能为空/重复，截止时间必须晚于创建时间。
    pub fn create_task(&mut self, request: CreateTask, now_ms: i64) -> Result<Task, OrchestratorError> {
        if request.task_id.trim().is_empty() {
            return Err(OrchestratorError::InvalidArgument("task_id 不能为空"));
        }
        if request.host_device_id.trim().is_empty() {
            return Err(OrchestratorError::InvalidArgument("host_device_id 不能为空"));
        }
        if request.instruction.trim().is_empty() {
            return Err(OrchestratorError::InvalidArgument("instruction 不能为空"));
        }
        if request.deadline_ts_ms <= now_ms {
            return Err(OrchestratorError::InvalidArgument("deadline_ts_ms 必须晚于当前时间"));
        }
        if self.tasks.contains_key(&request.task_id) {
            return Err(OrchestratorError::DuplicateId(request.task_id));
        }
        let task = Task {
            task_id: request.task_id.clone(),
            host_device_id: request.host_device_id,
            instruction: request.instruction,
            grant_id: request.grant_id,
            status: TaskStatus::Queued as i32,
            created_ts_ms: now_ms,
            deadline_ts_ms: request.deadline_ts_ms,
            updated_ts_ms: now_ms,
            failure_reason: String::new(),
            result_summary: String::new(),
            attempts: 0,
            requester: None,
        };
        self.tasks.insert(
            request.task_id,
            TaskRecord {
                task: task.clone(),
                max_attempts: self.config.max_attempts.max(1),
                approval_id: None,
                approval_expires_ts_ms: None,
                last_heartbeat_ts_ms: now_ms,
                handoff_reason: None,
            },
        );
        Ok(task)
    }

    pub fn task(&self, task_id: &str) -> Option<&Task> {
        self.tasks.get(task_id).map(|record| &record.task)
    }

    pub fn tasks(&self) -> Vec<&Task> {
        let mut tasks: Vec<&Task> = self.tasks.values().map(|record| &record.task).collect();
        tasks.sort_by(|left, right| {
            left.created_ts_ms.cmp(&right.created_ts_ms).then(left.task_id.cmp(&right.task_id))
        });
        tasks
    }

    pub fn pending_approval_id(&self, task_id: &str) -> Option<&str> {
        self.tasks.get(task_id).and_then(|record| record.approval_id.as_deref())
    }

    pub fn take_events(&mut self) -> Vec<TaskProgressEvent> {
        std::mem::take(&mut self.events)
    }

    fn transition(
        &mut self,
        task_id: &str,
        to: TaskStatus,
        message: impl Into<String>,
        now_ms: i64,
    ) -> Result<TaskProgressEvent, OrchestratorError> {
        let message = message.into();
        let record =
            self.tasks.get_mut(task_id).ok_or_else(|| OrchestratorError::NotFound(task_id.to_owned()))?;
        let from = task_status(record);
        if is_terminal(from) {
            return Err(OrchestratorError::InvalidTransition {
                task_id: task_id.to_owned(),
                from,
                action: "transition",
            });
        }
        record.task.status = to as i32;
        record.task.updated_ts_ms = now_ms;
        let event = TaskProgressEvent {
            task_id: record.task.task_id.clone(),
            session_id: String::new(),
            status: status_name(to),
            message,
            step: record.task.attempts,
            ts_ms: now_ms,
        };
        self.events.push(event.clone());
        Ok(event)
    }

    fn require_status(
        &self,
        task_id: &str,
        expected: TaskStatus,
        action: &'static str,
    ) -> Result<(), OrchestratorError> {
        let record =
            self.tasks.get(task_id).ok_or_else(|| OrchestratorError::NotFound(task_id.to_owned()))?;
        let from = task_status(record);
        if from != expected {
            return Err(OrchestratorError::InvalidTransition { task_id: task_id.to_owned(), from, action });
        }
        Ok(())
    }

    /// 调度与超时检查：启动排队任务、处理审批/心跳/截止时间超时。
    pub fn tick(&mut self, now_ms: i64) -> Vec<TaskProgressEvent> {
        let mut ids: Vec<String> = self.tasks.keys().cloned().collect();
        ids.sort();
        for task_id in ids {
            let Some(record) = self.tasks.get(&task_id) else { continue };
            let status = task_status(record);
            if is_terminal(status) {
                continue;
            }
            let deadline = record.task.deadline_ts_ms;
            if now_ms > deadline {
                let _ = self.transition(&task_id, TaskStatus::Failed, "deadline_exceeded", now_ms);
                if let Some(record) = self.tasks.get_mut(&task_id) {
                    record.task.failure_reason = "deadline_exceeded".into();
                }
                continue;
            }
            match status {
                TaskStatus::Queued => {
                    let online = self
                        .tasks
                        .get(&task_id)
                        .and_then(|record| self.devices.get(&record.task.host_device_id).copied())
                        .unwrap_or(true);
                    if online {
                        if let Some(record) = self.tasks.get_mut(&task_id) {
                            record.task.attempts = record.task.attempts.saturating_add(1);
                            record.last_heartbeat_ts_ms = now_ms;
                            record.approval_id = None;
                            record.approval_expires_ts_ms = None;
                            record.handoff_reason = None;
                        }
                        let _ = self.transition(&task_id, TaskStatus::Running, "started", now_ms);
                    }
                }
                TaskStatus::Running => {
                    let heartbeat =
                        self.tasks.get(&task_id).map(|record| record.last_heartbeat_ts_ms).unwrap_or(now_ms);
                    if now_ms - heartbeat > self.config.heartbeat_timeout_ms {
                        if let Some(record) = self.tasks.get_mut(&task_id) {
                            record.last_heartbeat_ts_ms = now_ms;
                        }
                        let _ = self.action_failed(&task_id, true, "executor_heartbeat_timeout", now_ms);
                    }
                }
                TaskStatus::WaitingApproval => {
                    let expired = self
                        .tasks
                        .get(&task_id)
                        .and_then(|record| record.approval_expires_ts_ms)
                        .is_some_and(|expires| now_ms > expires);
                    if expired {
                        if let Some(record) = self.tasks.get_mut(&task_id) {
                            record.approval_id = None;
                            record.approval_expires_ts_ms = None;
                        }
                        let _ = self.transition(&task_id, TaskStatus::Failed, "approval_timeout", now_ms);
                        if let Some(record) = self.tasks.get_mut(&task_id) {
                            record.task.failure_reason = "approval_timeout".into();
                        }
                    }
                }
                TaskStatus::WaitingHuman => {}
                _ => {}
            }
        }
        self.take_events()
    }

    /// 设备上线/离线；设备离线时正在运行的任务按可重试失败处理，失败次数耗尽则 Failed。
    pub fn set_device_online(
        &mut self,
        device_id: &str,
        online: bool,
        now_ms: i64,
    ) -> Result<Vec<TaskProgressEvent>, OrchestratorError> {
        self.devices.insert(device_id.to_owned(), online);
        if online {
            return Ok(self.tick(now_ms));
        }
        let running: Vec<String> = self
            .tasks
            .iter()
            .filter(|(_, record)| {
                record.task.host_device_id == device_id && task_status(record) == TaskStatus::Running
            })
            .map(|(id, _)| id.clone())
            .collect();
        for task_id in running {
            let _ = self.action_failed(&task_id, true, "device_offline", now_ms);
        }
        Ok(self.take_events())
    }

    pub fn heartbeat(&mut self, task_id: &str, now_ms: i64) -> Result<(), OrchestratorError> {
        self.require_status(task_id, TaskStatus::Running, "heartbeat")?;
        if let Some(record) = self.tasks.get_mut(task_id) {
            record.last_heartbeat_ts_ms = now_ms;
        }
        Ok(())
    }

    /// 动作/执行失败：可重试且仍有次数时回到 QUEUED，否则 FAILED。
    pub fn action_failed(
        &mut self,
        task_id: &str,
        retryable: bool,
        reason: &str,
        now_ms: i64,
    ) -> Result<TaskProgressEvent, OrchestratorError> {
        self.require_status(task_id, TaskStatus::Running, "action_failed")?;
        let (attempts, max_attempts) = {
            let record = self.tasks.get(task_id).expect("已检查任务存在");
            (record.task.attempts, record.max_attempts)
        };
        let should_retry = retryable && attempts < max_attempts;
        if let Some(record) = self.tasks.get_mut(task_id) {
            record.approval_id = None;
            record.approval_expires_ts_ms = None;
            record.handoff_reason = None;
        }
        let to = if should_retry { TaskStatus::Queued } else { TaskStatus::Failed };
        let event = self.transition(
            task_id,
            to,
            if should_retry { format!("retry:{reason}") } else { reason.to_owned() },
            now_ms,
        )?;
        if !should_retry {
            if let Some(record) = self.tasks.get_mut(task_id) {
                record.task.failure_reason = reason.to_owned();
            }
        }
        Ok(event)
    }

    /// 运行中任务收到网络中断（可重试失败）。
    pub fn on_network_lost(
        &mut self,
        task_id: &str,
        now_ms: i64,
    ) -> Result<TaskProgressEvent, OrchestratorError> {
        self.action_failed(task_id, true, "network_lost", now_ms)
    }

    /// 运行中任务所在设备重启（可重试失败）。
    pub fn on_device_rebooted(
        &mut self,
        task_id: &str,
        now_ms: i64,
    ) -> Result<TaskProgressEvent, OrchestratorError> {
        self.action_failed(task_id, true, "device_rebooted", now_ms)
    }

    /// 请求人工审批：RUNNING → WAITING_APPROVAL。
    pub fn request_approval(
        &mut self,
        task_id: &str,
        approval_id: &str,
        expires_ts_ms: i64,
        now_ms: i64,
    ) -> Result<TaskProgressEvent, OrchestratorError> {
        self.require_status(task_id, TaskStatus::Running, "request_approval")?;
        if approval_id.trim().is_empty() {
            return Err(OrchestratorError::InvalidArgument("approval_id 不能为空"));
        }
        let event = self.transition(task_id, TaskStatus::WaitingApproval, "approval_requested", now_ms)?;
        if let Some(record) = self.tasks.get_mut(task_id) {
            record.approval_id = Some(approval_id.to_owned());
            record.approval_expires_ts_ms = Some(expires_ts_ms);
        }
        Ok(event)
    }

    /// 审批结果：批准恢复 RUNNING；拒绝则 FAILED。
    pub fn resolve_approval(
        &mut self,
        task_id: &str,
        granted: bool,
        now_ms: i64,
    ) -> Result<TaskProgressEvent, OrchestratorError> {
        self.require_status(task_id, TaskStatus::WaitingApproval, "resolve_approval")?;
        if let Some(record) = self.tasks.get_mut(task_id) {
            record.approval_id = None;
            record.approval_expires_ts_ms = None;
        }
        if granted {
            if let Some(record) = self.tasks.get_mut(task_id) {
                record.last_heartbeat_ts_ms = now_ms;
            }
            self.transition(task_id, TaskStatus::Running, "approval_granted", now_ms)
        } else {
            if let Some(record) = self.tasks.get_mut(task_id) {
                record.task.failure_reason = "approval_denied".into();
            }
            self.transition(task_id, TaskStatus::Failed, "approval_denied", now_ms)
        }
    }

    /// 请求人工交接：RUNNING → WAITING_HUMAN。
    pub fn request_handoff(
        &mut self,
        task_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<TaskProgressEvent, OrchestratorError> {
        self.require_status(task_id, TaskStatus::Running, "request_handoff")?;
        let event = self.transition(
            task_id,
            TaskStatus::WaitingHuman,
            format!("handoff_requested:{reason}"),
            now_ms,
        )?;
        if let Some(record) = self.tasks.get_mut(task_id) {
            record.handoff_reason = Some(reason.to_owned());
        }
        Ok(event)
    }

    /// 人工处理完成后交还 AI：WAITING_HUMAN → RUNNING。
    pub fn resume_from_handoff(
        &mut self,
        task_id: &str,
        now_ms: i64,
    ) -> Result<TaskProgressEvent, OrchestratorError> {
        self.require_status(task_id, TaskStatus::WaitingHuman, "resume_from_handoff")?;
        if let Some(record) = self.tasks.get_mut(task_id) {
            record.handoff_reason = None;
            record.last_heartbeat_ts_ms = now_ms;
        }
        self.transition(task_id, TaskStatus::Running, "handoff_resumed", now_ms)
    }

    /// 任务成功。
    pub fn complete(
        &mut self,
        task_id: &str,
        summary: &str,
        now_ms: i64,
    ) -> Result<TaskProgressEvent, OrchestratorError> {
        self.require_status(task_id, TaskStatus::Running, "complete")?;
        let event = self.transition(task_id, TaskStatus::Succeeded, "succeeded", now_ms)?;
        if let Some(record) = self.tasks.get_mut(task_id) {
            record.task.result_summary = summary.to_owned();
            record.approval_id = None;
            record.approval_expires_ts_ms = None;
            record.handoff_reason = None;
        }
        Ok(event)
    }

    /// 终止任务（非终态均可取消）。
    pub fn cancel(&mut self, task_id: &str, now_ms: i64) -> Result<TaskProgressEvent, OrchestratorError> {
        let record =
            self.tasks.get(task_id).ok_or_else(|| OrchestratorError::NotFound(task_id.to_owned()))?;
        if is_terminal(task_status(record)) {
            return Err(OrchestratorError::InvalidTransition {
                task_id: task_id.to_owned(),
                from: task_status(record),
                action: "cancel",
            });
        }
        self.transition(task_id, TaskStatus::Cancelled, "cancelled", now_ms)
    }
}

pub mod http;
pub use http::http_router;

#[cfg(test)]
mod tests {
    use super::*;

    fn orchestrator(max_attempts: u32, heartbeat_timeout_ms: i64) -> TaskOrchestrator {
        TaskOrchestrator::new(OrchestratorConfig {
            max_attempts,
            approval_timeout_ms: 300_000,
            heartbeat_timeout_ms,
        })
    }

    fn create(orchestrator: &mut TaskOrchestrator, id: &str, device: &str, deadline: i64, now: i64) {
        orchestrator
            .create_task(
                CreateTask {
                    task_id: id.into(),
                    host_device_id: device.into(),
                    instruction: "修复打印机".into(),
                    grant_id: "grant-1".into(),
                    deadline_ts_ms: deadline,
                },
                now,
            )
            .expect("创建任务失败");
    }

    #[test]
    fn queued_runs_and_completes() {
        let mut orch = orchestrator(3, 30_000);
        create(&mut orch, "t1", "dev-1", 10_000, 100);
        let events = orch.tick(200);
        assert_eq!(orch.task("t1").unwrap().status, TaskStatus::Running as i32);
        assert_eq!(orch.task("t1").unwrap().attempts, 1);
        assert_eq!(events[0].status, "TASK_STATUS_RUNNING");
        orch.complete("t1", "已修复", 300).expect("完成任务失败");
        let task = orch.task("t1").unwrap();
        assert_eq!(task.status, TaskStatus::Succeeded as i32);
        assert_eq!(task.result_summary, "已修复");
        assert_eq!(
            orch.cancel("t1", 400),
            Err(OrchestratorError::InvalidTransition {
                task_id: "t1".into(),
                from: TaskStatus::Succeeded,
                action: "cancel",
            })
        );
    }

    #[test]
    fn device_offline_waits_and_deadline_fails_queued_task() {
        let mut orch = orchestrator(3, 30_000);
        orch.set_device_online("dev-1", false, 100).expect("设置设备失败");
        create(&mut orch, "t1", "dev-1", 1_000, 100);
        orch.tick(500);
        assert_eq!(orch.task("t1").unwrap().status, TaskStatus::Queued as i32);
        orch.tick(1_001);
        let task = orch.task("t1").unwrap();
        assert_eq!(task.status, TaskStatus::Failed as i32);
        assert_eq!(task.failure_reason, "deadline_exceeded");
    }

    #[test]
    fn approval_timeout_and_resolution_never_leave_waiting() {
        let mut orch = orchestrator(3, 30_000);
        create(&mut orch, "t-approve", "dev-1", 1_000_000, 100);
        create(&mut orch, "t-deny", "dev-1", 1_000_000, 100);
        create(&mut orch, "t-timeout", "dev-1", 1_000_000, 100);
        orch.tick(200);
        orch.request_approval("t-approve", "ap-1", 300_000, 300).unwrap();
        orch.request_approval("t-deny", "ap-2", 300_000, 300).unwrap();
        orch.request_approval("t-timeout", "ap-3", 300_100, 300).unwrap();
        orch.resolve_approval("t-approve", true, 400).unwrap();
        assert_eq!(orch.task("t-approve").unwrap().status, TaskStatus::Running as i32);
        orch.complete("t-approve", "ok", 500).unwrap();
        orch.resolve_approval("t-deny", false, 400).unwrap();
        assert_eq!(orch.task("t-deny").unwrap().status, TaskStatus::Failed as i32);
        // 审批超时：tick 必须将等待中的任务结束为 FAILED，不能停在 RUNNING/WAITING。
        orch.tick(300_200);
        assert_eq!(orch.task("t-timeout").unwrap().status, TaskStatus::Failed as i32);
        assert_eq!(orch.task("t-timeout").unwrap().failure_reason, "approval_timeout");
    }

    #[test]
    fn network_and_device_reboot_retry_until_attempts_exhausted() {
        let mut orch = orchestrator(2, 30_000);
        create(&mut orch, "t1", "dev-1", 10_000, 100);
        orch.tick(200);
        orch.on_network_lost("t1", 300).unwrap();
        assert_eq!(orch.task("t1").unwrap().status, TaskStatus::Queued as i32);
        orch.tick(400);
        assert_eq!(orch.task("t1").unwrap().status, TaskStatus::Running as i32);
        assert_eq!(orch.task("t1").unwrap().attempts, 2);
        orch.on_device_rebooted("t1", 500).unwrap();
        let task = orch.task("t1").unwrap();
        assert_eq!(task.status, TaskStatus::Failed as i32);
        assert_eq!(task.failure_reason, "device_rebooted");
    }

    #[test]
    fn device_offline_interrupts_running_tasks_without_stuck_state() {
        let mut orch = orchestrator(2, 30_000);
        create(&mut orch, "t1", "dev-1", 100_000, 100);
        orch.tick(200);
        let events = orch.set_device_online("dev-1", false, 300).unwrap();
        assert_eq!(orch.task("t1").unwrap().status, TaskStatus::Queued as i32);
        assert!(events.iter().any(|event| event.status == "TASK_STATUS_QUEUED"));
        // 设备重新上线后再次调度；仍在线心跳超时会回到 QUEUED 而不是卡在 RUNNING。
        orch.set_device_online("dev-1", true, 400).unwrap();
        assert_eq!(orch.task("t1").unwrap().status, TaskStatus::Running as i32);
        // 第二次尝试后心跳超时，次数已耗尽 → FAILED（同样不会卡在 RUNNING）。
        orch.tick(31_000);
        assert_eq!(orch.task("t1").unwrap().status, TaskStatus::Failed as i32);
        assert_eq!(orch.task("t1").unwrap().failure_reason, "executor_heartbeat_timeout");
    }

    #[test]
    fn heartbeat_timeout_retries_or_fails() {
        let mut orch = orchestrator(1, 1_000);
        create(&mut orch, "t1", "dev-1", 100_000, 100);
        orch.tick(200);
        orch.tick(1_201);
        let task = orch.task("t1").unwrap();
        assert_eq!(task.status, TaskStatus::Failed as i32);
        assert_eq!(task.failure_reason, "executor_heartbeat_timeout");
    }

    #[test]
    fn handoff_and_cancel_transitions() {
        let mut orch = orchestrator(3, 30_000);
        create(&mut orch, "t1", "dev-1", 100_000, 100);
        orch.tick(200);
        orch.request_handoff("t1", "验证码", 300).unwrap();
        assert_eq!(orch.task("t1").unwrap().status, TaskStatus::WaitingHuman as i32);
        orch.resume_from_handoff("t1", 400).unwrap();
        assert_eq!(orch.task("t1").unwrap().status, TaskStatus::Running as i32);
        orch.request_approval("t1", "ap-x", 500_000, 500).unwrap();
        orch.cancel("t1", 600).unwrap();
        assert_eq!(orch.task("t1").unwrap().status, TaskStatus::Cancelled as i32);
        assert_eq!(orch.task("t1").unwrap().failure_reason, "");
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        let mut orch = orchestrator(3, 30_000);
        let mut request = CreateTask {
            task_id: "t1".into(),
            host_device_id: "dev-1".into(),
            instruction: "x".into(),
            grant_id: "g".into(),
            deadline_ts_ms: 100,
        };
        assert_eq!(
            orch.create_task(request.clone(), 100),
            Err(OrchestratorError::InvalidArgument("deadline_ts_ms 必须晚于当前时间"))
        );
        request.deadline_ts_ms = 1000;
        request.task_id = " ".into();
        assert_eq!(
            orch.create_task(request.clone(), 100),
            Err(OrchestratorError::InvalidArgument("task_id 不能为空"))
        );
        request.task_id = "t1".into();
        orch.create_task(request.clone(), 100).unwrap();
        assert_eq!(orch.create_task(request, 100), Err(OrchestratorError::DuplicateId("t1".into())));
        assert_eq!(orch.heartbeat("missing", 200), Err(OrchestratorError::NotFound("missing".into())));
    }
}
