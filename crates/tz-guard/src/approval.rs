//! 高风险动作审批流（P4-3 / 7.4.4）：
//! 生成固定四行（谁/做什么/在哪/为什么）与动作前截图、目标高亮的审批卡片；
//! HIGH 可“批准本任务内同类操作”，CRITICAL 每次批准且必须强认证；
//! 审批超时（默认 5 分钟）自动视为拒绝；状态变化发出审批事件。

use std::collections::{HashMap, HashSet};
use tz_types::tz::action::v1::RiskLevel;
use tz_types::tz::common::v1::Rect;
use tz_types::tz::event::v1::{ApprovalRequest, ApprovalRequestedEvent, ApprovalResolvedEvent};
use tz_types::tz::session::v1::{ActorType, Grant};

/// 审批超时默认值：5 分钟。
pub const DEFAULT_APPROVAL_TIMEOUT_MS: i64 = 5 * 60 * 1000;

/// 审批卡片草稿：由动作引擎在 Local Guard 返回“需审批”时组装。
#[derive(Debug, Clone)]
pub struct ApprovalDraft {
    pub session_id: String,
    pub task_id: String,
    pub actor_type: ActorType,
    pub actor_display_name: String,
    /// 原始动作类型（如 click / run_command），用于同类操作批准与审计。
    pub action_kind: String,
    /// 目标应用（用于同类操作批准的键与“在哪”摘要的辅助信息）。
    pub app: String,
    /// 谁/做什么/在哪/为什么 中的“做什么”。
    pub action_summary: String,
    /// “在哪”。
    pub target_summary: String,
    /// “为什么”，引用任务原话。
    pub reason: String,
    pub risk: RiskLevel,
    /// 动作前截图（PNG/JPEG 等原始字节）。
    pub screenshot: Vec<u8>,
    /// 目标区域高亮。
    pub highlight: Option<Rect>,
    /// 自定义过期时间；为空则使用默认 5 分钟。
    pub expires_ts_ms: Option<i64>,
}

/// 审批决定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalDecision {
    Approve,
    Deny,
    /// 批准本任务内同类操作（仅 HIGH 且卡片允许时）。
    ApproveSameKind,
}

/// 审批状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Denied,
    TimedOut,
}

/// 审批事件（可直接包装进 `tz.event.v1.SessionEvent` 广播）。
#[derive(Debug, Clone, PartialEq)]
pub enum ApprovalEvent {
    Requested(ApprovalRequestedEvent),
    Resolved(ApprovalResolvedEvent),
}

/// 审批错误。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ApprovalError {
    #[error("审批请求未找到: {0}")]
    NotFound(String),
    #[error("审批请求缺少必填字段: {0}")]
    MissingField(&'static str),
    #[error("审批有效期必须晚于当前时间")]
    InvalidExpiry,
    #[error("审批已结束（{0:?}）")]
    AlreadyResolved(ApprovalStatus),
    #[error("审批已超时，按拒绝处理")]
    Expired,
    #[error("CRITICAL 动作批准必须完成强认证（生物识别/PIN）")]
    StrongAuthRequired,
    #[error("仅 HIGH 动作允许批准本任务内同类操作")]
    SameKindNotAllowed,
}

/// 同类操作批准键：同一任务内、同一动作类型、同一应用。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SameKindKey {
    task_id: String,
    action_kind: String,
    app: String,
}

#[derive(Debug, Clone)]
struct StoredApproval {
    request: ApprovalRequest,
    status: ApprovalStatus,
    action_kind: String,
    app: String,
    allow_same_kind: bool,
}

/// 审批存储（内存版；持久化与推送在后续接入）。
#[derive(Debug, Default)]
pub struct ApprovalStore {
    requests: HashMap<String, StoredApproval>,
    order: Vec<String>,
    same_kind: HashSet<SameKindKey>,
    next_id: u64,
    events: Vec<ApprovalEvent>,
}

impl ApprovalStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 创建审批请求并发出一条“审批请求已发出”事件。
    pub fn create(&mut self, draft: ApprovalDraft, now_ms: i64) -> Result<ApprovalRequest, ApprovalError> {
        if draft.actor_display_name.trim().is_empty() {
            return Err(ApprovalError::MissingField("actor_display_name"));
        }
        if draft.action_summary.trim().is_empty() {
            return Err(ApprovalError::MissingField("action_summary"));
        }
        if draft.target_summary.trim().is_empty() {
            return Err(ApprovalError::MissingField("target_summary"));
        }
        if draft.reason.trim().is_empty() {
            return Err(ApprovalError::MissingField("reason"));
        }
        if draft.screenshot.is_empty() {
            return Err(ApprovalError::MissingField("screenshot"));
        }
        let expires_ts_ms = draft.expires_ts_ms.unwrap_or(now_ms + DEFAULT_APPROVAL_TIMEOUT_MS);
        if expires_ts_ms <= now_ms {
            return Err(ApprovalError::InvalidExpiry);
        }
        // 仅 HIGH 允许“本任务内同类操作”；CRITICAL 每次都必须批准并强认证。
        let allow_same_kind = draft.risk == RiskLevel::High;
        self.next_id += 1;
        let approval_id = format!("ap-{}-{:04}", draft.task_id, self.next_id);
        let request = ApprovalRequest {
            approval_id: approval_id.clone(),
            session_id: draft.session_id,
            task_id: draft.task_id,
            actor_type: draft.actor_type as i32,
            actor_display_name: draft.actor_display_name,
            action_summary: draft.action_summary,
            target_summary: draft.target_summary,
            reason: draft.reason,
            risk: draft.risk as i32,
            screenshot: draft.screenshot,
            highlight: draft.highlight,
            allow_same_kind,
            expires_ts_ms,
        };
        let stored = StoredApproval {
            request: request.clone(),
            status: ApprovalStatus::Pending,
            action_kind: draft.action_kind,
            app: draft.app,
            allow_same_kind,
        };
        self.requests.insert(approval_id.clone(), stored);
        self.order.push(approval_id);
        self.events.push(ApprovalEvent::Requested(ApprovalRequestedEvent { request: Some(request.clone()) }));
        Ok(request)
    }

    /// 当前有效状态（超时未显式过期时也返回 TimedOut）。
    pub fn status(&self, approval_id: &str, now_ms: i64) -> Option<ApprovalStatus> {
        self.requests.get(approval_id).map(|stored| {
            if stored.status == ApprovalStatus::Pending && now_ms > stored.request.expires_ts_ms {
                ApprovalStatus::TimedOut
            } else {
                stored.status
            }
        })
    }

    pub fn request(&self, approval_id: &str) -> Option<&ApprovalRequest> {
        self.requests.get(approval_id).map(|stored| &stored.request)
    }

    pub fn pending(&self, now_ms: i64) -> Vec<&ApprovalRequest> {
        self.order
            .iter()
            .filter_map(|id| {
                let stored = self.requests.get(id)?;
                (stored.status == ApprovalStatus::Pending && now_ms <= stored.request.expires_ts_ms)
                    .then_some(&stored.request)
            })
            .collect()
    }

    /// 处理审批结果；超时按拒绝处理并发出事件。
    pub fn resolve(
        &mut self,
        approval_id: &str,
        decision: ApprovalDecision,
        resolver: &str,
        strong_auth: bool,
        now_ms: i64,
    ) -> Result<ApprovalResolvedEvent, ApprovalError> {
        let Some(stored) = self.requests.get_mut(approval_id) else {
            return Err(ApprovalError::NotFound(approval_id.to_owned()));
        };
        if stored.status != ApprovalStatus::Pending {
            return Err(ApprovalError::AlreadyResolved(stored.status));
        }
        if now_ms > stored.request.expires_ts_ms {
            stored.status = ApprovalStatus::TimedOut;
            let request = stored.request.clone();
            let event = ApprovalResolvedEvent {
                approval_id: approval_id.to_owned(),
                granted: false,
                resolved_by: "system".into(),
                decision: "timeout".into(),
                ts_ms: request.expires_ts_ms,
            };
            self.events.push(ApprovalEvent::Resolved(event));
            return Err(ApprovalError::Expired);
        }
        let risk = stored.request.risk; // i32
        let granted = match decision {
            ApprovalDecision::Approve => {
                if risk == RiskLevel::Critical as i32 && !strong_auth {
                    return Err(ApprovalError::StrongAuthRequired);
                }
                true
            }
            ApprovalDecision::Deny => false,
            ApprovalDecision::ApproveSameKind => {
                if !stored.allow_same_kind {
                    return Err(ApprovalError::SameKindNotAllowed);
                }
                true
            }
        };
        let decision_name = match decision {
            ApprovalDecision::Approve => "approved",
            ApprovalDecision::Deny => "denied",
            ApprovalDecision::ApproveSameKind => "approved_same_kind",
        };
        stored.status = if granted { ApprovalStatus::Approved } else { ApprovalStatus::Denied };
        if granted && decision == ApprovalDecision::ApproveSameKind {
            self.same_kind.insert(SameKindKey {
                task_id: stored.request.task_id.clone(),
                action_kind: stored.action_kind.clone(),
                app: stored.app.clone(),
            });
        }
        let event = ApprovalResolvedEvent {
            approval_id: approval_id.to_owned(),
            granted,
            resolved_by: resolver.to_owned(),
            decision: decision_name.to_owned(),
            ts_ms: now_ms,
        };
        self.events.push(ApprovalEvent::Resolved(event.clone()));
        Ok(event)
    }

    /// 批量处理已超时的审批，返回本次超时产生的拒绝事件。
    pub fn expire_stale(&mut self, now_ms: i64) -> Vec<ApprovalResolvedEvent> {
        let mut resolved = Vec::new();
        let ids: Vec<String> = self
            .order
            .iter()
            .filter(|id| {
                self.requests.get(*id).is_some_and(|stored| {
                    stored.status == ApprovalStatus::Pending && now_ms > stored.request.expires_ts_ms
                })
            })
            .cloned()
            .collect();
        for id in ids {
            if let Some(stored) = self.requests.get_mut(&id) {
                stored.status = ApprovalStatus::TimedOut;
                let event = ApprovalResolvedEvent {
                    approval_id: id,
                    granted: false,
                    resolved_by: "system".into(),
                    decision: "timeout".into(),
                    ts_ms: stored.request.expires_ts_ms,
                };
                self.events.push(ApprovalEvent::Resolved(event.clone()));
                resolved.push(event);
            }
        }
        resolved
    }

    /// 该任务内的同类动作是否已获得“不必逐次审批”的批准。
    pub fn is_same_kind_approved(&self, task_id: &str, action_kind: &str, app: &str) -> bool {
        self.same_kind.contains(&SameKindKey {
            task_id: task_id.to_owned(),
            action_kind: action_kind.to_owned(),
            app: app.to_owned(),
        })
    }

    pub fn take_events(&mut self) -> Vec<ApprovalEvent> {
        std::mem::take(&mut self.events)
    }
}

/// 由风险等级与动作上下文组装草稿的便捷函数；调用方仍需填入截图与摘要等展示信息。
#[allow(clippy::too_many_arguments)]
pub fn approval_draft(
    session_id: impl Into<String>,
    task_id: impl Into<String>,
    actor_type: ActorType,
    actor_display_name: impl Into<String>,
    action_kind: impl Into<String>,
    app: impl Into<String>,
    action_summary: impl Into<String>,
    target_summary: impl Into<String>,
    reason: impl Into<String>,
    risk: RiskLevel,
    screenshot: Vec<u8>,
    highlight: Option<Rect>,
    grant: Option<&Grant>,
) -> ApprovalDraft {
    let _ = grant;
    ApprovalDraft {
        session_id: session_id.into(),
        task_id: task_id.into(),
        actor_type,
        actor_display_name: actor_display_name.into(),
        action_kind: action_kind.into(),
        app: app.into(),
        action_summary: action_summary.into(),
        target_summary: target_summary.into(),
        reason: reason.into(),
        risk,
        screenshot,
        highlight,
        expires_ts_ms: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(risk: RiskLevel) -> ApprovalDraft {
        ApprovalDraft {
            session_id: "s-1".into(),
            task_id: "t-1".into(),
            actor_type: ActorType::Ai,
            actor_display_name: "remoteFuture AI".into(),
            action_kind: "click".into(),
            app: "explorer.exe".into(),
            action_summary: "删除 3 个文件".into(),
            target_summary: "D:\\报表\\2023".into(),
            reason: "用户原话：清理 2023 年旧报表".into(),
            risk,
            screenshot: vec![1, 2, 3],
            highlight: Some(Rect { x: 0.1, y: 0.2, width: 0.3, height: 0.1 }),
            expires_ts_ms: None,
        }
    }

    #[test]
    fn high_action_creates_complete_card_with_default_timeout() {
        let mut store = ApprovalStore::new();
        let request = store.create(draft(RiskLevel::High), 1_000).expect("创建失败");
        assert_eq!(request.actor_type, ActorType::Ai as i32);
        assert_eq!(request.action_summary, "删除 3 个文件");
        assert_eq!(request.target_summary, "D:\\报表\\2023");
        assert_eq!(request.reason, "用户原话：清理 2023 年旧报表");
        assert_eq!(request.screenshot, vec![1, 2, 3]);
        assert!(request.highlight.is_some());
        assert!(request.allow_same_kind, "HIGH 允许批准同类操作");
        assert_eq!(request.expires_ts_ms, 1_000 + DEFAULT_APPROVAL_TIMEOUT_MS);
        assert_eq!(store.status(&request.approval_id, 2_000), Some(ApprovalStatus::Pending));
        let events = store.take_events();
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0], ApprovalEvent::Requested(_)));
    }

    #[test]
    fn critical_requires_strong_auth_and_disallows_same_kind() {
        let mut store = ApprovalStore::new();
        let request = store.create(draft(RiskLevel::Critical), 1_000).expect("创建失败");
        assert!(!request.allow_same_kind, "CRITICAL 不提供同类审批按钮");
        assert_eq!(
            store.resolve(&request.approval_id, ApprovalDecision::Approve, "parent", false, 2_000),
            Err(ApprovalError::StrongAuthRequired)
        );
        assert_eq!(store.status(&request.approval_id, 2_000), Some(ApprovalStatus::Pending));
        let resolved = store
            .resolve(&request.approval_id, ApprovalDecision::Approve, "parent", true, 2_000)
            .expect("强认证批准失败");
        assert!(resolved.granted);
        assert_eq!(resolved.decision, "approved");
        assert_eq!(
            store.resolve(&request.approval_id, ApprovalDecision::Approve, "parent", true, 3_000),
            Err(ApprovalError::AlreadyResolved(ApprovalStatus::Approved))
        );
        let mut store = ApprovalStore::new();
        let critical = store.create(draft(RiskLevel::Critical), 1_000).expect("创建失败");
        assert_eq!(
            store.resolve(&critical.approval_id, ApprovalDecision::ApproveSameKind, "parent", true, 2_000),
            Err(ApprovalError::SameKindNotAllowed)
        );
    }

    #[test]
    fn approve_same_kind_records_only_high_scope() {
        let mut store = ApprovalStore::new();
        let request = store.create(draft(RiskLevel::High), 1_000).expect("创建失败");
        let resolved = store
            .resolve(&request.approval_id, ApprovalDecision::ApproveSameKind, "parent", false, 2_000)
            .expect("同类批准失败");
        assert!(resolved.granted);
        assert_eq!(resolved.decision, "approved_same_kind");
        assert!(store.is_same_kind_approved("t-1", "click", "explorer.exe"));
        assert!(!store.is_same_kind_approved("t-2", "click", "explorer.exe"));
        assert!(!store.is_same_kind_approved("t-1", "type_text", "explorer.exe"));
        assert!(!store.is_same_kind_approved("t-1", "click", "WeChat.exe"));
    }

    #[test]
    fn timeout_is_denial_and_expire_stale_emits_events() {
        let mut store = ApprovalStore::new();
        let request = store.create(draft(RiskLevel::High), 1_000).expect("创建失败");
        let expiry = request.expires_ts_ms;
        assert_eq!(
            store.resolve(&request.approval_id, ApprovalDecision::Approve, "parent", true, expiry + 1),
            Err(ApprovalError::Expired)
        );
        assert_eq!(store.status(&request.approval_id, expiry + 1), Some(ApprovalStatus::TimedOut));
        let events = store.take_events();
        assert!(events.iter().any(|event| matches!(
            event,
            ApprovalEvent::Resolved(ApprovalResolvedEvent { granted: false, decision, .. }) if decision == "timeout"
        )));

        let mut store = ApprovalStore::new();
        let request = store.create(draft(RiskLevel::High), 1_000).expect("创建失败");
        let resolved = store.expire_stale(1_000 + DEFAULT_APPROVAL_TIMEOUT_MS + 1);
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].approval_id, request.approval_id);
        assert!(!resolved[0].granted);
        assert_eq!(
            store.status(&request.approval_id, 1_000 + DEFAULT_APPROVAL_TIMEOUT_MS + 1),
            Some(ApprovalStatus::TimedOut)
        );
        assert!(store.pending(1_000 + DEFAULT_APPROVAL_TIMEOUT_MS + 1).is_empty());
    }

    #[test]
    fn deny_records_resolution_and_missing_fields_rejected() {
        let mut store = ApprovalStore::new();
        let request = store.create(draft(RiskLevel::High), 1_000).expect("创建失败");
        let resolved = store
            .resolve(&request.approval_id, ApprovalDecision::Deny, "parent", false, 2_000)
            .expect("拒绝失败");
        assert!(!resolved.granted);
        assert_eq!(resolved.decision, "denied");
        assert_eq!(store.status(&request.approval_id, 2_000), Some(ApprovalStatus::Denied));

        let mut invalid = draft(RiskLevel::High);
        invalid.screenshot.clear();
        assert_eq!(store.create(invalid, 1_000), Err(ApprovalError::MissingField("screenshot")));
        let mut invalid = draft(RiskLevel::High);
        invalid.expires_ts_ms = Some(1_000);
        assert_eq!(store.create(invalid, 1_000), Err(ApprovalError::InvalidExpiry));
    }
}
