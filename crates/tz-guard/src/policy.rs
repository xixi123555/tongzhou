//! 基于 Cedar 的策略终检（云端 gateway 与被控端 Local Guard 使用同一套策略）。
//!
//! 策略语义来自实施方案 6.5：
//! - 只有 `ai` 与 `human_remote` 通过 Grant 范围（应用/路径/域名/动作类型/过期时间）执行；
//! - 风险高于 `max_auto_risk` 的动作必须进入审批；CRITICAL 必须有强认证（生物识别/PIN）；
//! - 任何解析或求值失败都按拒绝处理（fail closed）。

use cedar_policy::{Authorizer, Context, Decision, Entities, EntityUid, PolicySet, Request};
use serde_json::json;
use std::str::FromStr;
use tz_types::tz::action::v1::RiskLevel;
use tz_types::tz::session::v1::{ActorType, Grant};

/// 内置基础策略（`services/policy/policies/base.cedar` 与此保持一致）。
pub const BASE_POLICY: &str = r#"
// AI 与人控制端在授权范围内、风险不超过自动阈值且未过期时可直接执行。
permit (
  principal is TZ::Actor,
  action == TZ::Action::"act",
  resource is TZ::Target
)
when {
  (principal.type == "ai" || principal.type == "human_remote") &&
  (context.grant.allowed_apps.isEmpty() || context.grant.allowed_apps.contains(resource.app)) &&
  (resource.path == "" || context.grant.allowed_paths.contains(resource.path)) &&
  (resource.domain == "" || context.grant.allowed_domains.contains(resource.domain)) &&
  (context.grant.allowed_action_kinds.isEmpty() || context.grant.allowed_action_kinds.contains(context.action_kind)) &&
  context.now_ts_ms <= context.grant.expires_ts_ms &&
  context.risk <= context.grant.max_auto_risk
};

// 经过人工批准的动作：HIGH 需要批准，CRITICAL 还需要强认证；范围与有效期不可被批准绕过。
permit (
  principal is TZ::Actor,
  action == TZ::Action::"act",
  resource is TZ::Target
)
when {
  (principal.type == "ai" || principal.type == "human_remote") &&
  context.approval.granted == true &&
  (context.risk != 4 || context.approval.strong_auth == true) &&
  (context.grant.allowed_apps.isEmpty() || context.grant.allowed_apps.contains(resource.app)) &&
  (resource.path == "" || context.grant.allowed_paths.contains(resource.path)) &&
  (resource.domain == "" || context.grant.allowed_domains.contains(resource.domain)) &&
  (context.grant.allowed_action_kinds.isEmpty() || context.grant.allowed_action_kinds.contains(context.action_kind)) &&
  context.now_ts_ms <= context.grant.expires_ts_ms
};

// CRITICAL 未获得强认证时一律禁止（即使企业策略放宽也不可调低）。
forbid (
  principal,
  action,
  resource
)
when {
  context.risk == 4 &&
  !(context.approval.granted == true && context.approval.strong_auth == true)
};

// 授权过期后不可执行任何动作。
forbid (
  principal,
  action,
  resource
)
when {
  context.now_ts_ms > context.grant.expires_ts_ms
};
"#;

/// 审批上下文。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ApprovalContext {
    pub granted: bool,
    pub strong_auth: bool,
}

/// 一次策略判定输入。
#[derive(Debug, Clone)]
pub struct PolicyRequest {
    pub actor_type: ActorType,
    pub actor_id: String,
    /// 例如 click / type_text / run_command。
    pub action_kind: String,
    pub app: String,
    pub path: String,
    pub domain: String,
    pub risk: RiskLevel,
    pub grant: Option<Grant>,
    pub approval: ApprovalContext,
    pub now_ms: i64,
}

/// 策略判定结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyDecision {
    Allow,
    RequiresApproval,
    Deny { reason: String },
}

/// 策略初始化或求值错误。
#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    #[error("策略文本无效: {0}")]
    InvalidPolicy(String),
    #[error("策略求值失败: {0}")]
    Evaluation(String),
}

/// 内嵌 Cedar 的本地策略引擎。
#[derive(Clone)]
pub struct PolicyEngine {
    policies: PolicySet,
}

impl PolicyEngine {
    /// 使用内置基础策略创建引擎。
    pub fn new() -> Result<Self, PolicyError> {
        Self::from_policy_text(BASE_POLICY)
    }

    /// 从 Cedar 策略文本创建引擎（企业策略覆盖时使用）。
    pub fn from_policy_text(text: &str) -> Result<Self, PolicyError> {
        let policies =
            PolicySet::from_str(text).map_err(|error| PolicyError::InvalidPolicy(error.to_string()))?;
        Ok(Self { policies })
    }

    /// 策略集合中的规则数量。
    pub fn policy_count(&self) -> usize {
        self.policies.policies().count()
    }

    /// 判定一次动作请求。
    pub fn evaluate(&self, request: &PolicyRequest) -> PolicyDecision {
        let Some(grant) = &request.grant else {
            return PolicyDecision::Deny { reason: "missing_grant".into() };
        };
        if request.now_ms > grant.expires_ts_ms {
            return PolicyDecision::Deny { reason: "grant_expired".into() };
        }
        if let Some(reason) = self.scope_violation(request, grant) {
            return PolicyDecision::Deny { reason };
        }
        match self.cedar_decision(request, grant, request.approval) {
            Ok(true) => PolicyDecision::Allow,
            Ok(false) => {
                // 用“已批准且强认证”的假想上下文再判一次：若能放行，说明只差审批。
                let hypothetical = ApprovalContext { granted: true, strong_auth: true };
                match self.cedar_decision(request, grant, hypothetical) {
                    Ok(true) => PolicyDecision::RequiresApproval,
                    Ok(false) => PolicyDecision::Deny { reason: "policy_denied".into() },
                    Err(error) => PolicyDecision::Deny { reason: format!("policy_error: {error}") },
                }
            }
            Err(error) => PolicyDecision::Deny { reason: format!("policy_error: {error}") },
        }
    }

    /// 不经过 Cedar 的快速范围检查，用于给出可读拒绝原因并减少无效求值。
    fn scope_violation(&self, request: &PolicyRequest, grant: &Grant) -> Option<String> {
        if !matches!(request.actor_type, ActorType::Ai | ActorType::HumanRemote) {
            return Some("actor_not_permitted".into());
        }
        if !grant.allowed_apps.is_empty() && !grant.allowed_apps.iter().any(|app| app == &request.app) {
            return Some("app_not_allowed".into());
        }
        if !request.path.is_empty() && !grant.allowed_paths.iter().any(|path| path == &request.path) {
            return Some("path_not_allowed".into());
        }
        if !request.domain.is_empty() && !grant.allowed_domains.iter().any(|domain| domain == &request.domain)
        {
            return Some("domain_not_allowed".into());
        }
        if !grant.allowed_action_kinds.is_empty()
            && !grant.allowed_action_kinds.iter().any(|kind| kind == &request.action_kind)
        {
            return Some("action_not_allowed".into());
        }
        None
    }

    fn cedar_decision(
        &self,
        request: &PolicyRequest,
        grant: &Grant,
        approval: ApprovalContext,
    ) -> Result<bool, PolicyError> {
        let actor_type = match request.actor_type {
            ActorType::Ai => "ai",
            ActorType::HumanRemote => "human_remote",
            ActorType::HumanLocal => "human_local",
            ActorType::System => "system",
            ActorType::Unspecified => "unspecified",
        };
        let entities_json = json!([
            {
                "uid": { "type": "TZ::Actor", "id": request.actor_id },
                "attrs": { "type": actor_type },
                "parents": []
            },
            {
                "uid": { "type": "TZ::Target", "id": "target" },
                "attrs": {
                    "app": request.app,
                    "path": request.path,
                    "domain": request.domain,
                    "action_kind": request.action_kind
                },
                "parents": []
            },
            {
                "uid": { "type": "TZ::Action", "id": "act" },
                "attrs": {},
                "parents": []
            }
        ]);
        let entities = Entities::from_json_value(entities_json, None)
            .map_err(|error| PolicyError::Evaluation(error.to_string()))?;
        let context_json = json!({
            "grant": {
                "allowed_apps": grant.allowed_apps,
                "allowed_paths": grant.allowed_paths,
                "allowed_domains": grant.allowed_domains,
                "allowed_action_kinds": grant.allowed_action_kinds,
                "max_auto_risk": grant.max_auto_risk,
                "expires_ts_ms": grant.expires_ts_ms
            },
            "risk": request.risk as i32,
            "action_kind": request.action_kind,
            "now_ts_ms": request.now_ms,
            "approval": {
                "granted": approval.granted,
                "strong_auth": approval.strong_auth
            }
        });
        let context = Context::from_json_value(context_json, None)
            .map_err(|error| PolicyError::Evaluation(error.to_string()))?;
        let principal =
            EntityUid::from_str(&format!("TZ::Actor::\"{}\"", escape_entity_id(&request.actor_id)))
                .map_err(|error| PolicyError::Evaluation(error.to_string()))?;
        let action = EntityUid::from_str("TZ::Action::\"act\"")
            .map_err(|error| PolicyError::Evaluation(error.to_string()))?;
        let resource = EntityUid::from_str("TZ::Target::\"target\"")
            .map_err(|error| PolicyError::Evaluation(error.to_string()))?;
        let cedar_request = Request::new(principal, action, resource, context, None)
            .map_err(|error| PolicyError::Evaluation(error.to_string()))?;
        let response = Authorizer::new().is_authorized(&cedar_request, &self.policies, &entities);
        Ok(response.decision() == Decision::Allow)
    }
}

impl Default for PolicyEngine {
    fn default() -> Self {
        // 基础策略是常量，解析失败属于编程错误；这里回退到空策略集（默认拒绝）避免 panic。
        Self::new().unwrap_or_else(|_| Self { policies: PolicySet::new() })
    }
}

fn escape_entity_id(id: &str) -> String {
    id.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant() -> Grant {
        Grant {
            grant_id: "g-1".into(),
            intent_text: "修复打印机无法打印".into(),
            allowed_apps: vec!["printui.exe".into(), "control.exe".into()],
            allowed_paths: vec!["C:\\Windows\\System32\\printui.exe".into()],
            allowed_domains: vec!["localhost".into()],
            allowed_action_kinds: vec!["click".into(), "type_text".into(), "observe".into()],
            max_auto_risk: RiskLevel::Medium as i32,
            redaction: 2,
            expires_ts_ms: 10_000,
            allow_file_transfer: false,
            issued_by: "local-user".into(),
        }
    }

    fn base_request(risk: RiskLevel) -> PolicyRequest {
        PolicyRequest {
            actor_type: ActorType::Ai,
            actor_id: "ai-1".into(),
            action_kind: "click".into(),
            app: "control.exe".into(),
            path: String::new(),
            domain: String::new(),
            risk,
            grant: Some(grant()),
            approval: ApprovalContext::default(),
            now_ms: 1_000,
        }
    }

    #[test]
    fn engine_loads_base_policy() {
        let engine = PolicyEngine::new().expect("加载基础策略失败");
        assert_eq!(engine.policy_count(), 4);
    }

    #[test]
    fn scope_risk_expiry_and_approval_rules() {
        let engine = PolicyEngine::new().expect("加载基础策略失败");
        assert_eq!(engine.evaluate(&base_request(RiskLevel::Low)), PolicyDecision::Allow);
        assert_eq!(engine.evaluate(&base_request(RiskLevel::Medium)), PolicyDecision::Allow);

        let mut high = base_request(RiskLevel::High);
        assert_eq!(engine.evaluate(&high), PolicyDecision::RequiresApproval);
        high.approval = ApprovalContext { granted: true, strong_auth: false };
        assert_eq!(engine.evaluate(&high), PolicyDecision::Allow);

        let mut critical = base_request(RiskLevel::Critical);
        assert_eq!(engine.evaluate(&critical), PolicyDecision::RequiresApproval);
        critical.approval = ApprovalContext { granted: true, strong_auth: false };
        assert_eq!(engine.evaluate(&critical), PolicyDecision::RequiresApproval);
        critical.approval = ApprovalContext { granted: true, strong_auth: true };
        assert_eq!(engine.evaluate(&critical), PolicyDecision::Allow);

        let mut out_of_app = base_request(RiskLevel::Low);
        out_of_app.app = "WeChat.exe".into();
        assert_eq!(engine.evaluate(&out_of_app), PolicyDecision::Deny { reason: "app_not_allowed".into() });

        let mut out_of_domain = base_request(RiskLevel::Low);
        out_of_domain.domain = "wechat.com".into();
        assert_eq!(
            engine.evaluate(&out_of_domain),
            PolicyDecision::Deny { reason: "domain_not_allowed".into() }
        );

        let mut out_of_path = base_request(RiskLevel::Low);
        out_of_path.path = "D:\\secret.txt".into();
        assert_eq!(engine.evaluate(&out_of_path), PolicyDecision::Deny { reason: "path_not_allowed".into() });

        let mut out_of_kind = base_request(RiskLevel::Low);
        out_of_kind.action_kind = "run_command".into();
        assert_eq!(
            engine.evaluate(&out_of_kind),
            PolicyDecision::Deny { reason: "action_not_allowed".into() }
        );

        let mut expired = base_request(RiskLevel::Low);
        expired.now_ms = 10_001;
        assert_eq!(engine.evaluate(&expired), PolicyDecision::Deny { reason: "grant_expired".into() });

        let mut local = base_request(RiskLevel::Low);
        local.actor_type = ActorType::HumanLocal;
        assert_eq!(engine.evaluate(&local), PolicyDecision::Deny { reason: "actor_not_permitted".into() });

        let mut missing = base_request(RiskLevel::Low);
        missing.grant = None;
        assert_eq!(engine.evaluate(&missing), PolicyDecision::Deny { reason: "missing_grant".into() });
    }

    #[test]
    fn empty_apps_and_action_kinds_are_unrestricted_but_paths_and_domains_stay_whitelisted() {
        let engine = PolicyEngine::new().expect("加载基础策略失败");
        let mut request = base_request(RiskLevel::Low);
        let mut broad = grant();
        broad.allowed_apps.clear();
        broad.allowed_action_kinds.clear();
        request.grant = Some(broad.clone());
        request.app = "anything.exe".into();
        request.action_kind = "key_combo".into();
        assert_eq!(engine.evaluate(&request), PolicyDecision::Allow);

        // 路径、域名是白名单：列表为空时不允许访问具体路径/域名。
        request.path = "D:\\any".into();
        assert_eq!(engine.evaluate(&request), PolicyDecision::Deny { reason: "path_not_allowed".into() });
        request.path.clear();
        request.domain = "example.com".into();
        assert_eq!(engine.evaluate(&request), PolicyDecision::Deny { reason: "domain_not_allowed".into() });

        // 即使范围放宽，过期仍然拒绝。
        request.domain.clear();
        broad.expires_ts_ms = 500;
        request.grant = Some(broad);
        assert_eq!(engine.evaluate(&request), PolicyDecision::Deny { reason: "grant_expired".into() });
    }

    #[test]
    fn at_least_200_policy_cases_match_expected_decisions() {
        let engine = PolicyEngine::new().expect("加载基础策略失败");
        let risks = [RiskLevel::Low, RiskLevel::Medium, RiskLevel::High, RiskLevel::Critical];
        let max_auto = [RiskLevel::Low, RiskLevel::Medium, RiskLevel::High, RiskLevel::Critical];
        let approval_states = [(false, false), (true, false), (true, true)];
        let apps = ["control.exe", "WeChat.exe"];
        let kinds = ["click", "run_command"];
        let expiries = [1_000i64, 10_000i64];
        let nows = [500i64, 5_000i64, 20_000i64];
        let mut cases = 0usize;
        for risk in risks {
            for auto in max_auto {
                for (granted, strong) in approval_states {
                    for app in apps {
                        for kind in kinds {
                            for expires in expiries {
                                for now in nows {
                                    let mut request = base_request(risk);
                                    let mut g = grant();
                                    g.max_auto_risk = auto as i32;
                                    g.expires_ts_ms = expires;
                                    request.grant = Some(g);
                                    request.risk = risk;
                                    request.app = app.into();
                                    request.action_kind = kind.into();
                                    request.now_ms = now;
                                    request.approval = ApprovalContext { granted, strong_auth: strong };
                                    let decision = engine.evaluate(&request);
                                    let expected = if now > expires {
                                        PolicyDecision::Deny { reason: "grant_expired".into() }
                                    } else if app != "control.exe" {
                                        PolicyDecision::Deny { reason: "app_not_allowed".into() }
                                    } else if kind != "click" {
                                        PolicyDecision::Deny { reason: "action_not_allowed".into() }
                                    } else if risk == RiskLevel::Critical {
                                        if granted && strong {
                                            PolicyDecision::Allow
                                        } else {
                                            PolicyDecision::RequiresApproval
                                        }
                                    } else if (risk as i32) <= (auto as i32) || granted {
                                        PolicyDecision::Allow
                                    } else {
                                        PolicyDecision::RequiresApproval
                                    };
                                    assert_eq!(decision, expected, "失败用例：{request:?}");
                                    cases += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(cases >= 200, "策略用例数不足：{cases}");
    }

    #[test]
    fn invalid_policy_text_is_rejected() {
        assert!(PolicyEngine::from_policy_text("permit(").is_err());
    }
}
