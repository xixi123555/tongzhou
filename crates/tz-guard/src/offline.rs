//! 被控端策略缓存与离线行为：缓存最近一次策略；离线且无缓存时只允许 LOW 动作。

use crate::policy::{PolicyDecision, PolicyEngine, PolicyError, PolicyRequest};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tz_types::tz::action::v1::RiskLevel;

/// 云端下发的策略快照（按版本递增）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PolicyBundle {
    pub version: u64,
    pub policy_text: String,
    pub updated_ts_ms: i64,
}

/// 本地磁盘策略缓存，原子写入避免半截文件。
pub struct PolicyCache {
    path: PathBuf,
}

impl PolicyCache {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<Option<PolicyBundle>, PolicyError> {
        if !self.path.exists() {
            return Ok(None);
        }
        let raw = std::fs::read_to_string(&self.path)
            .map_err(|error| PolicyError::InvalidPolicy(error.to_string()))?;
        let bundle: PolicyBundle =
            serde_json::from_str(&raw).map_err(|error| PolicyError::InvalidPolicy(error.to_string()))?;
        Ok(Some(bundle))
    }

    /// 仅接受比现有缓存更新的策略版本；写入成功后才替换旧文件。
    pub fn save_if_newer(&self, bundle: &PolicyBundle) -> Result<bool, PolicyError> {
        if let Some(existing) = self.load()? {
            if bundle.version <= existing.version {
                return Ok(false);
            }
        }
        // 保存前先验证策略文本可以解析，避免下发坏策略把守卫锁死。
        PolicyEngine::from_policy_text(&bundle.policy_text)?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| PolicyError::InvalidPolicy(error.to_string()))?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let raw = serde_json::to_string_pretty(bundle)
            .map_err(|error| PolicyError::InvalidPolicy(error.to_string()))?;
        std::fs::write(&tmp, raw).map_err(|error| PolicyError::InvalidPolicy(error.to_string()))?;
        std::fs::rename(&tmp, &self.path).map_err(|error| PolicyError::InvalidPolicy(error.to_string()))?;
        Ok(true)
    }

    /// 离线判定：有缓存时使用缓存策略；无缓存时只允许 LOW 动作（默认拒绝非 LOW）。
    pub fn evaluate_offline(&self, request: &PolicyRequest) -> Result<PolicyDecision, PolicyError> {
        match self.load()? {
            Some(bundle) => {
                let engine = PolicyEngine::from_policy_text(&bundle.policy_text)?;
                Ok(engine.evaluate(request))
            }
            None => Ok(offline_without_cache(request.risk)),
        }
    }
}

/// 缓存缺失时的离线默认策略：仅 LOW 放行，其余一律拒绝。
pub fn offline_without_cache(risk: RiskLevel) -> PolicyDecision {
    if risk == RiskLevel::Low {
        PolicyDecision::Allow
    } else {
        PolicyDecision::Deny { reason: "policy_cache_missing".into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::ApprovalContext;
    use tz_types::tz::session::v1::{ActorType, Grant};

    fn request(risk: RiskLevel) -> PolicyRequest {
        PolicyRequest {
            actor_type: ActorType::Ai,
            actor_id: "ai".into(),
            action_kind: "click".into(),
            app: "app".into(),
            path: String::new(),
            domain: String::new(),
            risk,
            grant: Some(Grant {
                grant_id: "g".into(),
                intent_text: "t".into(),
                allowed_apps: vec!["app".into()],
                allowed_paths: vec![],
                allowed_domains: vec![],
                allowed_action_kinds: vec![],
                max_auto_risk: RiskLevel::Medium as i32,
                redaction: 2,
                expires_ts_ms: i64::MAX,
                allow_file_transfer: false,
                issued_by: "local".into(),
            }),
            approval: ApprovalContext::default(),
            now_ms: 1,
        }
    }

    #[test]
    fn missing_cache_allows_only_low() {
        let dir = std::env::temp_dir().join(format!("tz-guard-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = PolicyCache::new(dir.join("policy.json"));
        assert!(cache.load().expect("读取失败").is_none());
        assert_eq!(cache.evaluate_offline(&request(RiskLevel::Low)).expect("失败"), PolicyDecision::Allow);
        assert_eq!(
            cache.evaluate_offline(&request(RiskLevel::Medium)).expect("失败"),
            PolicyDecision::Deny { reason: "policy_cache_missing".into() }
        );
        assert_eq!(
            cache.evaluate_offline(&request(RiskLevel::High)).expect("失败"),
            PolicyDecision::Deny { reason: "policy_cache_missing".into() }
        );
        assert_eq!(
            cache.evaluate_offline(&request(RiskLevel::Critical)).expect("失败"),
            PolicyDecision::Deny { reason: "policy_cache_missing".into() }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_accepts_only_newer_versions_and_uses_cached_policy() {
        let dir = std::env::temp_dir().join(format!("tz-guard-cache-v-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = PolicyCache::new(dir.join("policy.json"));
        let bundle = PolicyBundle {
            version: 2,
            policy_text: crate::policy::BASE_POLICY.to_owned(),
            updated_ts_ms: 100,
        };
        assert!(cache.save_if_newer(&bundle).expect("保存失败"));
        let loaded = cache.load().expect("读取失败").expect("缺少缓存");
        assert_eq!(loaded.version, 2);
        assert_eq!(cache.evaluate_offline(&request(RiskLevel::Low)).expect("失败"), PolicyDecision::Allow);
        assert_eq!(
            cache.evaluate_offline(&request(RiskLevel::High)).expect("失败"),
            PolicyDecision::RequiresApproval
        );
        // 旧版本或相同版本不会覆盖。
        assert!(!cache.save_if_newer(&PolicyBundle { version: 1, ..bundle.clone() }).expect("失败"));
        assert!(!cache.save_if_newer(&bundle).expect("失败"));
        // 坏策略被拒绝，旧缓存保持有效。
        let bad = PolicyBundle { version: 3, policy_text: "permit(".into(), updated_ts_ms: 200 };
        assert!(cache.save_if_newer(&bad).is_err());
        assert_eq!(cache.load().expect("失败").expect("缺少缓存").version, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
