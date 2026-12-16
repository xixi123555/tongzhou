//! 按意图授权（Grant）：预置授权模板、授权生效/到期自动收回与策略判定封装。
//!
//! 授权由被控端用户确认后生效；策略终检始终把当前有效 Grant 注入请求，到期后不再提供，
//! 由 [`PolicyEngine`] 按拒绝处理（非 LOW 动作默认拒绝）。

use crate::policy::{PolicyDecision, PolicyEngine, PolicyRequest};
use tz_types::tz::action::v1::RiskLevel;
use tz_types::tz::session::v1::{Grant, RedactionLevel};

/// 默认授权有效期：30 分钟。
pub const DEFAULT_GRANT_TTL_MS: i64 = 30 * 60 * 1000;
/// 完全控制授权有效期：60 分钟。
pub const FULL_CONTROL_GRANT_TTL_MS: i64 = 60 * 60 * 1000;

/// 预置授权模板（P2-4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantTemplate {
    /// 只看屏幕。
    ViewOnly,
    /// 修打印机。
    FixPrinter,
    /// 处理网络问题。
    Network,
    /// 完全控制（HIGH 需审批，CRITICAL 需强认证审批）。
    FullControl,
}

impl GrantTemplate {
    pub const ALL: [GrantTemplate; 4] = [
        GrantTemplate::ViewOnly,
        GrantTemplate::FixPrinter,
        GrantTemplate::Network,
        GrantTemplate::FullControl,
    ];

    pub fn purpose(self) -> &'static str {
        match self {
            Self::ViewOnly => "只看屏幕",
            Self::FixPrinter => "修复打印机无法打印",
            Self::Network => "处理网络问题",
            Self::FullControl => "完全控制",
        }
    }

    /// 生成一份待被控端用户确认的授权草案（未设置 grant_id 与 issued_by）。
    pub fn draft(self, now_ms: i64) -> Grant {
        let common_actions = vec![
            "observe".into(),
            "click".into(),
            "type_text".into(),
            "key_combo".into(),
            "set_value".into(),
            "invoke".into(),
            "scroll".into(),
            "focus_window".into(),
            "wait_for".into(),
        ];
        match self {
            Self::ViewOnly => Grant {
                grant_id: String::new(),
                intent_text: self.purpose().into(),
                allowed_apps: Vec::new(),
                allowed_paths: Vec::new(),
                allowed_domains: Vec::new(),
                allowed_action_kinds: vec!["observe".into(), "scroll".into(), "focus_window".into()],
                max_auto_risk: RiskLevel::Low as i32,
                redaction: RedactionLevel::Standard as i32,
                expires_ts_ms: now_ms + DEFAULT_GRANT_TTL_MS,
                allow_file_transfer: false,
                issued_by: String::new(),
            },
            Self::FixPrinter => Grant {
                grant_id: String::new(),
                intent_text: self.purpose().into(),
                allowed_apps: vec!["printui.exe".into(), "control.exe".into(), "SystemSettings.exe".into()],
                allowed_paths: vec!["C:\\Windows\\System32\\printui.exe".into(), "D:\\Printers".into()],
                allowed_domains: Vec::new(),
                allowed_action_kinds: common_actions,
                max_auto_risk: RiskLevel::Medium as i32,
                redaction: RedactionLevel::Standard as i32,
                expires_ts_ms: now_ms + DEFAULT_GRANT_TTL_MS,
                allow_file_transfer: false,
                issued_by: String::new(),
            },
            Self::Network => Grant {
                grant_id: String::new(),
                intent_text: self.purpose().into(),
                allowed_apps: vec![
                    "ncpa.cpl".into(),
                    "control.exe".into(),
                    "SystemSettings.exe".into(),
                    "ms-settings".into(),
                ],
                allowed_paths: Vec::new(),
                allowed_domains: Vec::new(),
                allowed_action_kinds: common_actions,
                max_auto_risk: RiskLevel::Medium as i32,
                redaction: RedactionLevel::Standard as i32,
                expires_ts_ms: now_ms + DEFAULT_GRANT_TTL_MS,
                allow_file_transfer: false,
                issued_by: String::new(),
            },
            Self::FullControl => Grant {
                grant_id: String::new(),
                intent_text: self.purpose().into(),
                allowed_apps: Vec::new(),
                allowed_paths: Vec::new(),
                allowed_domains: Vec::new(),
                allowed_action_kinds: Vec::new(),
                max_auto_risk: RiskLevel::Medium as i32,
                redaction: RedactionLevel::Standard as i32,
                expires_ts_ms: now_ms + FULL_CONTROL_GRANT_TTL_MS,
                allow_file_transfer: true,
                issued_by: String::new(),
            },
        }
    }
}

/// 授权管理错误。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum GrantError {
    #[error("授权用途不能为空")]
    EmptyPurpose,
    #[error("授权有效期必须晚于当前时间")]
    AlreadyExpired,
}

/// 当前会话的授权状态；授权到期自动失效（读取时按时间判断）。
#[derive(Debug, Default)]
pub struct GrantStore {
    active: Option<Grant>,
}

impl GrantStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 被控端用户确认授权后生效：填入 grant_id 与签发人。
    pub fn accept(
        &mut self,
        mut grant: Grant,
        grant_id: impl Into<String>,
        issued_by: impl Into<String>,
        now_ms: i64,
    ) -> Result<&Grant, GrantError> {
        if grant.intent_text.trim().is_empty() {
            return Err(GrantError::EmptyPurpose);
        }
        if grant.expires_ts_ms <= now_ms {
            return Err(GrantError::AlreadyExpired);
        }
        grant.grant_id = grant_id.into();
        grant.issued_by = issued_by.into();
        self.active = Some(grant);
        Ok(self.active.as_ref().expect("刚写入授权"))
    }

    /// 返回当前有效授权；到期自动收回。
    pub fn active(&mut self, now_ms: i64) -> Option<&Grant> {
        if self.active.as_ref().is_some_and(|grant| grant.expires_ts_ms <= now_ms) {
            self.active = None;
        }
        self.active.as_ref()
    }

    pub fn revoke(&mut self) {
        self.active = None;
    }

    /// 用当前有效授权执行策略终检；到期或无授权时由策略引擎拒绝。
    pub fn evaluate(
        &mut self,
        engine: &PolicyEngine,
        request: &PolicyRequest,
        now_ms: i64,
    ) -> PolicyDecision {
        let mut request = request.clone();
        request.now_ms = now_ms;
        request.grant = self.active(now_ms).cloned();
        engine.evaluate(&request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::ApprovalContext;
    use tz_types::tz::session::v1::ActorType;

    fn request(actor_type: ActorType) -> PolicyRequest {
        PolicyRequest {
            actor_type,
            actor_id: "ai-1".into(),
            action_kind: "click".into(),
            app: "control.exe".into(),
            path: String::new(),
            domain: String::new(),
            risk: RiskLevel::Medium,
            grant: None,
            approval: ApprovalContext::default(),
            now_ms: 0,
        }
    }

    #[test]
    fn fix_printer_grant_allows_print_settings_and_denies_wechat() {
        let engine = PolicyEngine::new().expect("加载策略失败");
        let mut store = GrantStore::new();
        let draft = GrantTemplate::FixPrinter.draft(1_000);
        store.accept(draft, "grant-1", "local-user", 1_000).expect("接受授权失败");
        let mut req = request(ActorType::Ai);
        assert_eq!(store.evaluate(&engine, &req, 2_000), PolicyDecision::Allow);
        // 打开微信（不在授权应用内）被拒绝。
        req.app = "WeChat.exe".into();
        assert_eq!(
            store.evaluate(&engine, &req, 2_000),
            PolicyDecision::Deny { reason: "app_not_allowed".into() }
        );
        // 授权到期后普通动作也被拒绝。
        req.app = "control.exe".into();
        let expired_at = draft_expiry(&store);
        assert_eq!(
            store.evaluate(&engine, &req, expired_at),
            PolicyDecision::Deny { reason: "missing_grant".into() }
        );
    }

    fn draft_expiry(store: &GrantStore) -> i64 {
        store.active.as_ref().map(|grant| grant.expires_ts_ms).unwrap_or(i64::MAX)
    }

    #[test]
    fn view_only_template_rejects_click_but_allows_observe() {
        let engine = PolicyEngine::new().expect("加载策略失败");
        let mut store = GrantStore::new();
        let draft = GrantTemplate::ViewOnly.draft(1_000);
        store.accept(draft, "grant-view", "local-user", 1_000).expect("接受授权失败");
        let mut req = request(ActorType::HumanRemote);
        req.action_kind = "observe".into();
        req.app = "anything.exe".into();
        req.risk = RiskLevel::Low;
        assert_eq!(store.evaluate(&engine, &req, 2_000), PolicyDecision::Allow);
        req.action_kind = "click".into();
        assert_eq!(
            store.evaluate(&engine, &req, 2_000),
            PolicyDecision::Deny { reason: "action_not_allowed".into() }
        );
    }

    #[test]
    fn full_control_requires_strong_auth_for_critical_actions() {
        let engine = PolicyEngine::new().expect("加载策略失败");
        let mut store = GrantStore::new();
        let draft = GrantTemplate::FullControl.draft(1_000);
        store.accept(draft, "grant-full", "local-user", 1_000).expect("接受授权失败");
        let mut req = request(ActorType::Ai);
        req.action_kind = "run_command".into();
        req.risk = RiskLevel::Critical;
        req.app = "Terminal".into();
        assert_eq!(store.evaluate(&engine, &req, 2_000), PolicyDecision::RequiresApproval);
        req.approval = ApprovalContext { granted: true, strong_auth: true };
        assert_eq!(store.evaluate(&engine, &req, 2_000), PolicyDecision::Allow);
    }

    #[test]
    fn accept_rejects_empty_purpose_and_expired_draft() {
        let mut store = GrantStore::new();
        let mut draft = GrantTemplate::FixPrinter.draft(1_000);
        draft.intent_text = "  ".into();
        assert_eq!(store.accept(draft, "g", "u", 1_000).unwrap_err(), GrantError::EmptyPurpose);
        let draft = GrantTemplate::FixPrinter.draft(1_000);
        let after_expiry = 1_000 + DEFAULT_GRANT_TTL_MS + 1;
        assert_eq!(store.accept(draft, "g", "u", after_expiry).unwrap_err(), GrantError::AlreadyExpired);
    }
}
