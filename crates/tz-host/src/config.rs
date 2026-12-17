//! 被控端本地配置：设备码、访问码、信令地址与画质偏好。
//!
//! 配置保存在 `TZ_CONFIG_DIR` 或系统配置目录下的 `config.json`，文件权限在 Unix 上为 0600。

use anyhow::{Context, Result};
use directories::ProjectDirs;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use tz_types::tz::transport::v1::QualityPreset;

const DEV_SIGNAL_URL: &str = "ws://127.0.0.1:7002/ws";
const PACKAGED_SIGNAL_URL: &str = "wss://tthh.top/remotefuture/ws";

/// 默认信令地址：编译时配置优先；开发构建连本机信令，打包产物连生产云信令。
fn default_signal_url() -> String {
    default_signal_url_for(option_env!("TZ_DEFAULT_SIGNAL_URL"), cfg!(debug_assertions))
}

fn default_signal_url_for(configured: Option<&str>, debug_build: bool) -> String {
    if let Some(url) = configured.map(str::trim).filter(|url| !url.is_empty()) {
        return url.to_owned();
    }
    if debug_build { DEV_SIGNAL_URL } else { PACKAGED_SIGNAL_URL }.to_owned()
}

/// 本地配置结构。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostConfig {
    pub device_id: String,
    pub access_code: String,
    pub host_name: String,
    pub signal_url: String,
    pub allow_incoming: bool,
    /// 已被本机允许后续免访问码重连的控制端令牌摘要；旧版配置缺省为空。
    #[serde(default)]
    pub trusted_controller_token_hashes: Vec<String>,
    /// auto / smooth / hd / original
    pub quality: String,
    pub force_software: bool,
}

impl HostConfig {
    fn generate() -> Self {
        Self {
            device_id: random_device_id(),
            access_code: random_access_code(),
            host_name: "remoteFuture 主机".to_owned(),
            signal_url: default_signal_url(),
            allow_incoming: true,
            trusted_controller_token_hashes: Vec::new(),
            quality: "auto".to_owned(),
            force_software: false,
        }
    }

    pub fn quality_preset(&self) -> QualityPreset {
        quality_from_str(&self.quality)
    }
}

/// 解析画质字符串。
pub fn quality_from_str(value: &str) -> QualityPreset {
    match value.trim().to_ascii_lowercase().as_str() {
        "smooth" => QualityPreset::Smooth,
        "hd" => QualityPreset::Hd,
        "original" => QualityPreset::Original,
        _ => QualityPreset::Auto,
    }
}

/// 画质枚举转配置文件字符串。
pub fn quality_to_str(value: QualityPreset) -> &'static str {
    match value {
        QualityPreset::Smooth => "smooth",
        QualityPreset::Hd => "hd",
        QualityPreset::Original => "original",
        QualityPreset::Auto | QualityPreset::Unspecified => "auto",
    }
}

fn random_device_id() -> String {
    let mut rng = rand::thread_rng();
    let first = rng.gen_range(1..=9);
    let rest: u64 = rng.gen_range(0..100_000_000);
    format!("{first}{rest:08}")
}

fn random_access_code() -> String {
    const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut rng = rand::thread_rng();
    (0..6).map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char).collect()
}

/// 配置目录：优先 `TZ_CONFIG_DIR`，否则系统配置目录下的 remoteFuture。
pub fn config_dir() -> Result<PathBuf> {
    if let Ok(dir) = std::env::var("TZ_CONFIG_DIR") {
        if !dir.trim().is_empty() {
            return Ok(PathBuf::from(dir));
        }
    }
    let dirs = ProjectDirs::from("com", "remotefuture", "remoteFuture").context("无法定位本地配置目录")?;
    Ok(dirs.config_dir().to_path_buf())
}

/// 读取配置；不存在时生成并保存。
pub fn load_or_create() -> Result<(HostConfig, PathBuf)> {
    let dir = config_dir()?;
    load_or_create_in(&dir)
}

/// 在指定目录读取或创建配置，便于测试与自定义路径。
pub fn load_or_create_in(dir: &Path) -> Result<(HostConfig, PathBuf)> {
    fs::create_dir_all(dir).with_context(|| format!("创建配置目录失败: {}", dir.display()))?;
    let path = dir.join("config.json");
    if path.exists() {
        let raw = fs::read_to_string(&path).with_context(|| format!("读取配置失败: {}", path.display()))?;
        let config: HostConfig =
            serde_json::from_str(&raw).with_context(|| format!("配置格式无效: {}", path.display()))?;
        return Ok((config, path));
    }
    let config = HostConfig::generate();
    save(&config, &path)?;
    Ok((config, path))
}

/// 保存配置并收紧权限。
pub fn save(config: &HostConfig, path: &Path) -> Result<()> {
    let raw = serde_json::to_string_pretty(config)?;
    fs::write(path, raw).with_context(|| format!("写入配置失败: {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_strings_roundtrip() {
        for preset in [QualityPreset::Auto, QualityPreset::Smooth, QualityPreset::Hd, QualityPreset::Original]
        {
            assert_eq!(quality_from_str(quality_to_str(preset)), preset);
        }
        assert_eq!(quality_from_str("unknown"), QualityPreset::Auto);
    }

    #[test]
    fn creates_and_reloads_config_in_temp_dir() {
        let dir = std::env::temp_dir().join(format!("tz-host-config-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (created, path) = load_or_create_in(&dir).expect("创建配置失败");
        assert_eq!(created.device_id.len(), 9);
        assert!(created.device_id.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(created.access_code.len(), 6);
        assert!(path.exists());
        let (reloaded, _) = load_or_create_in(&dir).expect("重读配置失败");
        assert_eq!(created.device_id, reloaded.device_id);
        assert_eq!(created.access_code, reloaded.access_code);
        assert!(reloaded.trusted_controller_token_hashes.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_config_without_trusted_controllers_stays_readable() {
        let dir = std::env::temp_dir().join(format!("tz-host-config-legacy-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("创建旧版配置目录失败");
        let path = dir.join("config.json");
        fs::write(
            &path,
            r#"{
              "device_id": "123456789",
              "access_code": "abc234",
              "host_name": "旧版主机",
              "signal_url": "ws://127.0.0.1:7002/ws",
              "allow_incoming": true,
              "quality": "auto",
              "force_software": false
            }"#,
        )
        .expect("写入旧版配置失败");
        let (config, _) = load_or_create_in(&dir).expect("旧版配置应可读取");
        assert_eq!(config.device_id, "123456789");
        assert!(config.trusted_controller_token_hashes.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_trusted_controller_token_hashes() {
        let dir = std::env::temp_dir().join(format!("tz-host-config-trust-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (mut config, path) = load_or_create_in(&dir).expect("创建配置失败");
        config.trusted_controller_token_hashes = vec!["a".repeat(64), "b".repeat(64)];
        save(&config, &path).expect("保存配置失败");
        let (reloaded, _) = load_or_create_in(&dir).expect("重读配置失败");
        assert_eq!(reloaded.trusted_controller_token_hashes, config.trusted_controller_token_hashes);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_signal_url_depends_on_build_profile() {
        assert_eq!(default_signal_url_for(None, true), "ws://127.0.0.1:7002/ws");
        assert_eq!(default_signal_url_for(None, false), "wss://tthh.top/remotefuture/ws");
        assert_eq!(default_signal_url_for(Some("  "), false), "wss://tthh.top/remotefuture/ws");
        assert_eq!(
            default_signal_url_for(Some(" wss://relay.example.com/ws "), false),
            "wss://relay.example.com/ws"
        );
    }
}
