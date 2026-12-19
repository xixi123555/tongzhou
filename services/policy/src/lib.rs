//! 策略管理与下发服务（P2-2）：版本化保存 Cedar 策略、校验语法与提供被控端缓存快照。
//!
//! P2 先提供可测试的领域库与基础策略文件；gRPC 下发接口与 Postgres 持久化在后续接入
//! （见 docs/adr/0003-identity-in-memory-store.md 的渐进落库说明）。

use thiserror::Error;
use tz_guard::{PolicyBundle, PolicyEngine};

/// 服务名，用于日志、指标与 trace。
pub const SERVICE_NAME: &str = "policy";

/// 被控端默认使用的基础策略（与 `policies/base.cedar` 一致）。
pub const BASE_POLICY_TEXT: &str = include_str!("../policies/base.cedar");

#[derive(Debug, Error)]
pub enum PolicyStoreError {
    #[error("策略文本无效: {0}")]
    InvalidPolicy(String),
    #[error("策略版本必须严格递增（当前 {current}，提交 {submitted}）")]
    NonIncreasingVersion { current: u64, submitted: u64 },
}

/// 版本化策略仓库。每次更新都会校验 Cedar 语法并生成可下发的 [`PolicyBundle`]。
#[derive(Debug)]
pub struct PolicyStore {
    current: PolicyBundle,
    history: Vec<PolicyBundle>,
}

impl Default for PolicyStore {
    fn default() -> Self {
        Self::new()
    }
}

impl PolicyStore {
    /// 以基础策略创建版本 1。
    pub fn new() -> Self {
        let current = PolicyBundle { version: 1, policy_text: BASE_POLICY_TEXT.to_owned(), updated_ts_ms: 0 };
        Self { current: current.clone(), history: vec![current] }
    }

    pub fn current(&self) -> &PolicyBundle {
        &self.current
    }

    pub fn history(&self) -> &[PolicyBundle] {
        &self.history
    }

    /// 发布新版本策略；版本必须递增且文本可解析。
    pub fn update(
        &mut self,
        version: u64,
        policy_text: String,
        updated_ts_ms: i64,
    ) -> Result<&PolicyBundle, PolicyStoreError> {
        if version <= self.current.version {
            return Err(PolicyStoreError::NonIncreasingVersion {
                current: self.current.version,
                submitted: version,
            });
        }
        PolicyEngine::from_policy_text(&policy_text)
            .map_err(|error| PolicyStoreError::InvalidPolicy(error.to_string()))?;
        let bundle = PolicyBundle { version, policy_text, updated_ts_ms };
        self.history.push(bundle.clone());
        self.current = bundle;
        Ok(&self.current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_policy_file_matches_guard_constant() {
        // Rust 编译器会把源码换行归一化为 LF，而 include_str! 会保留文件字节；
        // Windows 开启 autocrlf 时策略文件可能是 CRLF，比较前统一换行。
        let policy_file = BASE_POLICY_TEXT.replace("\r\n", "\n");
        let guard_constant = tz_guard::BASE_POLICY.replace("\r\n", "\n");
        assert_eq!(policy_file.trim(), guard_constant.trim());
    }

    #[test]
    fn versions_increase_and_invalid_policies_are_rejected() {
        let mut store = PolicyStore::new();
        assert_eq!(store.current().version, 1);
        assert!(store.update(1, BASE_POLICY_TEXT.to_owned(), 10).is_err());
        assert!(store.update(2, "permit(".to_owned(), 20).is_err());
        let updated = store.update(2, format!("{BASE_POLICY_TEXT}\n// v2\n"), 30).expect("更新失败");
        assert_eq!(updated.version, 2);
        assert_eq!(updated.updated_ts_ms, 30);
        assert_eq!(store.history().len(), 2);
        assert_eq!(store.current().version, 2);
    }
}
