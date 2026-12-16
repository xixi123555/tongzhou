//! 限时 TURN 凭证签发（coturn REST API 兼容）。
//!
//! 用户名格式为 `<unix 过期时间>:<随机串>`，密码为
//! `base64(HMAC-SHA1(共享密钥, 用户名))`。coturn 需启用 `use-auth-secret` 并使用同一共享密钥。

use anyhow::{ensure, Result};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use rand::RngCore;
use ring::hmac;
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};
use tz_types::tz::transport::v1::IceServer;

pub const MIN_SECRET_LEN: usize = 16;
pub const MIN_TTL_SECS: u64 = 60;
pub const MAX_TTL_SECS: u64 = 7 * 24 * 60 * 60;

/// TURN 签发配置。共享密钥不会出现在 `Debug` 输出中。
#[derive(Clone)]
pub struct TurnConfig {
    urls: Vec<String>,
    hmac_key: hmac::Key,
    ttl_secs: u64,
}

impl TurnConfig {
    pub fn new(urls: Vec<String>, secret: String, ttl_secs: u64) -> Result<Self> {
        let urls: Vec<String> =
            urls.into_iter().map(|url| url.trim().to_owned()).filter(|url| !url.is_empty()).collect();
        ensure!(!urls.is_empty(), "开启 TURN 凭证签发需要至少一个 TURN 地址");
        for url in &urls {
            ensure!(
                url.starts_with("turn:") || url.starts_with("turns:"),
                "TURN 地址必须以 turn: 或 turns: 开头: {url}"
            );
        }
        ensure!(secret.len() >= MIN_SECRET_LEN, "TURN 共享密钥至少需要 {MIN_SECRET_LEN} 个字节");
        ensure!(
            (MIN_TTL_SECS..=MAX_TTL_SECS).contains(&ttl_secs),
            "TURN 凭证 TTL 必须在 {MIN_TTL_SECS}–{MAX_TTL_SECS} 秒之间"
        );
        let hmac_key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret.as_bytes());
        Ok(Self { urls, hmac_key, ttl_secs })
    }

    /// 生成一组带过期时间的 TURN 凭证，每次使用新的随机后缀。
    pub fn issue(&self) -> IceServer {
        let expires = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0)
            .saturating_add(self.ttl_secs);
        let mut suffix = [0u8; 8];
        rand::rngs::OsRng.fill_bytes(&mut suffix);
        let username = format!("{expires}:{}", hex(&suffix));
        let tag = hmac::sign(&self.hmac_key, username.as_bytes());
        IceServer { urls: self.urls.clone(), username, credential: BASE64.encode(tag.as_ref()) }
    }
}

impl fmt::Debug for TurnConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TurnConfig")
            .field("urls", &self.urls)
            .field("secret", &"<redacted>")
            .field("ttl_secs", &self.ttl_secs)
            .finish()
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_short_secret_and_bad_urls() {
        assert!(TurnConfig::new(vec!["turn:127.0.0.1:3478".into()], "short".into(), 3600).is_err());
        assert!(TurnConfig::new(vec!["http://bad".into()], "0123456789abcdef".into(), 3600).is_err());
        assert!(TurnConfig::new(vec![], "0123456789abcdef".into(), 3600).is_err());
    }

    #[test]
    fn issues_time_limited_credentials() {
        let config = TurnConfig::new(vec!["turn:127.0.0.1:3478".into()], "0123456789abcdef".into(), 3600)
            .expect("配置有效");
        let first = config.issue();
        let second = config.issue();
        assert_eq!(first.urls, vec!["turn:127.0.0.1:3478"]);
        assert!(first.username.contains(':'));
        assert_ne!(first.username, second.username);
        assert!(!first.credential.is_empty());
    }
}
