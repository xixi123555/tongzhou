//! 发布工程（P10-3）核心：更新渠道/灰度分桶与崩溃报告脱敏落盘。
//!
//! 更新渠道配置在 `deploy/release/channels.json`；崩溃报告只记录版本、系统、panic 位置与
//! 回溯栈，不包含屏幕截图、键入文本、剪贴板或 panic payload，满足“崩溃上报不含屏幕内容”。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 更新渠道配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseManifest {
    pub schema_version: u32,
    pub min_supported_version: String,
    pub channels: Vec<UpdateChannel>,
    #[serde(default)]
    pub platforms: Vec<String>,
}

/// 单个更新渠道。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateChannel {
    pub name: String,
    pub endpoint: String,
    /// 灰度阶段百分比，例如 [1, 10, 50, 100]。
    pub rollout_stages: Vec<u8>,
    #[serde(default)]
    pub description: String,
}

/// 发布配置错误。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ReleaseError {
    #[error("渠道 {0} 的灰度阶段必须为 1..=100 且按递增顺序")]
    InvalidRolloutStages(String),
    #[error("渠道名称不能为空")]
    EmptyChannelName,
}

impl ReleaseManifest {
    pub fn validate(&self) -> Result<(), ReleaseError> {
        for channel in &self.channels {
            if channel.name.trim().is_empty() {
                return Err(ReleaseError::EmptyChannelName);
            }
            if channel.rollout_stages.is_empty()
                || channel.rollout_stages.iter().any(|stage| *stage == 0 || *stage > 100)
            {
                return Err(ReleaseError::InvalidRolloutStages(channel.name.clone()));
            }
            if channel.rollout_stages.windows(2).any(|pair| pair[0] >= pair[1]) {
                return Err(ReleaseError::InvalidRolloutStages(channel.name.clone()));
            }
        }
        Ok(())
    }

    pub fn channel(&self, name: &str) -> Option<&UpdateChannel> {
        self.channels.iter().find(|channel| channel.name == name)
    }
}

/// 解析渠道配置（schema 字段使用 camelCase）。
pub fn manifest_from_str(text: &str) -> Result<ReleaseManifest, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let manifest = ReleaseManifest {
        schema_version: value.get("schemaVersion").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
        min_supported_version: value
            .get("minSupportedVersion")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned(),
        channels: value
            .get("channels")
            .and_then(|v| v.as_array())
            .map(|channels| {
                channels
                    .iter()
                    .filter_map(|channel| {
                        Some(UpdateChannel {
                            name: channel.get("name")?.as_str()?.to_owned(),
                            endpoint: channel.get("endpoint")?.as_str()?.to_owned(),
                            rollout_stages: channel
                                .get("rolloutStages")?
                                .as_array()?
                                .iter()
                                .filter_map(|stage| stage.as_u64().map(|value| value as u8))
                                .collect(),
                            description: channel
                                .get("description")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_owned(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        platforms: value
            .get("platforms")
            .and_then(|v| v.as_array())
            .map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect())
            .unwrap_or_default(),
    };
    Ok(manifest)
}

/// 设备灰度分桶：对 device_id + version 做稳定 FNV-1a，映射到 0..100。
pub fn rollout_bucket(device_id: &str, version: &str) -> u8 {
    let mut hash: u32 = 2_166_136_261;
    for byte in device_id.as_bytes().iter().chain(b":").chain(version.as_bytes()) {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    (hash % 100) as u8
}

/// 设备是否处于指定灰度百分比内（`percent=1` 即 1%）。
pub fn device_in_rollout(device_id: &str, version: &str, percent: u8) -> bool {
    rollout_bucket(device_id, version) < percent
}

/// 崩溃报告：不包含屏幕内容、键入文本、剪贴板与 panic payload。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashReport {
    pub app_version: String,
    pub os: String,
    pub arch: String,
    pub panic_location: String,
    pub backtrace: String,
    pub timestamp_ms: i64,
}

impl CrashReport {
    pub fn from_panic(location: &str, backtrace: &str) -> Self {
        Self {
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            panic_location: sanitize_text(location),
            backtrace: sanitize_text(backtrace),
            timestamp_ms: now_ms(),
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_millis() as i64).unwrap_or(0)
}

/// 脱敏日志/回溯文本：移除 data URL、长 base64/十六进制块与常见密钥形态。
pub fn sanitize_text(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut run = String::new();
    let is_token_char = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '/' | '=' | '-' | '_');
    for ch in chars.by_ref() {
        if is_token_char(ch) {
            run.push(ch);
        } else {
            flush_token(&mut result, &mut run);
            result.push(ch);
        }
    }
    flush_token(&mut result, &mut run);
    // data:image/...;base64,... 前缀后紧跟的内容通常已被截断/替换；再保护一次常见模式。
    while let Some(start) = result.find("data:image/") {
        let end = result[start..]
            .find(['\n', ' ', '\t', '\r'])
            .map(|offset| start + offset)
            .unwrap_or(result.len());
        result.replace_range(start..end, "<redacted-data-url>");
    }
    result
}

fn flush_token(result: &mut String, run: &mut String) {
    if run.len() >= 40
        && run.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '/' | '=' | '-' | '_'))
    {
        // 长 token 可能是 base64 截图、JWT 或剪贴板内容；只保留长度提示。
        result.push_str(&format!("<redacted-token:{}>", run.len()));
    } else {
        result.push_str(run);
    }
    run.clear();
}

/// 将崩溃报告写入目录（文件名含时间戳）；返回写入路径。
pub fn write_crash_report(dir: &Path, report: &CrashReport) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("crash-{}.json", report.timestamp_ms));
    let mut sanitized = report.clone();
    sanitized.panic_location = sanitize_text(&sanitized.panic_location);
    sanitized.backtrace = sanitize_text(&sanitized.backtrace);
    let text = serde_json::to_string_pretty(&sanitized).map_err(std::io::Error::other)?;
    std::fs::write(&path, text)?;
    Ok(path)
}

/// 安装 panic hook：崩溃时写脱敏报告到 `crash_dir`，然后继续调用原 hook。
pub fn install_panic_hook(crash_dir: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|location| format!("{}:{}:{}", location.file(), location.line(), location.column()))
            .unwrap_or_else(|| "unknown".into());
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        let report = CrashReport::from_panic(&location, &backtrace);
        let _ = write_crash_report(&crash_dir, &report);
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = include_str!("../../../deploy/release/channels.json");

    #[test]
    fn release_manifest_parses_and_validates() {
        let manifest = manifest_from_str(MANIFEST).expect("解析发布配置失败");
        assert_eq!(manifest.channels.len(), 3);
        manifest.validate().expect("配置校验失败");
        let beta = manifest.channel("beta").expect("缺少 beta 渠道");
        assert_eq!(beta.rollout_stages, vec![1, 10, 50, 100]);
        assert!(manifest.channel("internal").expect("缺少 internal").rollout_stages == vec![100]);
        assert!(manifest.platforms.iter().any(|platform| platform == "macos-aarch64"));
    }

    #[test]
    fn rollout_bucketing_is_deterministic_and_bounded() {
        let versions = ["0.1.0", "0.2.0"];
        for device in ["device-a", "device-b", "device-c"] {
            for version in versions {
                let bucket = rollout_bucket(device, version);
                assert!(bucket < 100);
                assert_eq!(bucket, rollout_bucket(device, version));
                assert!(device_in_rollout(device, version, 100));
                assert!(!device_in_rollout(device, version, 0));
                assert_eq!(device_in_rollout(device, version, 50), bucket < 50);
            }
        }
    }

    #[test]
    fn rollout_1_percent_does_not_include_everyone() {
        let mut included = 0usize;
        for index in 0..1000 {
            if device_in_rollout(&format!("device-{index}"), "0.2.0", 1) {
                included += 1;
            }
        }
        assert!(included <= 30, "1% 灰度不应包含过多设备: {included}/1000");
    }

    #[test]
    fn crash_report_excludes_screen_content_and_redacts_tokens() {
        let report = CrashReport {
            app_version: "0.2.0".into(),
            os: "macos".into(),
            arch: "aarch64".into(),
            panic_location: "src/main.rs:10:5".into(),
            backtrace: format!(
                "frame data:image/png;base64,{} and token {} and normal frame",
                "A".repeat(200),
                "B".repeat(80)
            ),
            timestamp_ms: 1_700_000_000_000,
        };
        let path = std::env::temp_dir().join(format!("tz-release-test-{}", std::process::id()));
        let file = write_crash_report(&path, &report).expect("写崩溃报告失败");
        let text = std::fs::read_to_string(&file).expect("读崩溃报告失败");
        assert!(text.contains("<redacted-token:"));
        assert!(text.contains("<redacted-data-url>"));
        assert!(!text.contains(&"A".repeat(200)));
        assert!(!text.contains(&"B".repeat(80)));
        let keys: serde_json::Value = serde_json::from_str(&text).expect("报告不是 JSON");
        assert!(keys.get("panic_location").is_some());
        assert!(keys.get("screenshot").is_none());
        assert!(keys.get("clipboard").is_none());
        assert!(keys.get("typed_text").is_none());
        let _ = std::fs::remove_dir_all(&path);
        assert!(!crash_report_contains_screen_terms(&text));
    }

    fn crash_report_contains_screen_terms(text: &str) -> bool {
        // 报告字段中不出现屏幕内容相关键（panic_location 字段名本身除外）。
        ["\"screenshot\"", "\"screen\"", "\"clipboard\"", "\"typed_text\""]
            .iter()
            .any(|term| text.contains(term))
    }
}
