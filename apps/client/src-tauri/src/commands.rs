//! 桌面端暴露给前端（控制端 + 本机设备卡片）的 Tauri 命令。

use crate::permissions::{self, PermissionStatus};
use crate::state::AppState;
use tauri::State;
use tz_host::{normalize_signal_url, HostSnapshot};

#[tauri::command]
pub fn get_host_snapshot(state: State<'_, AppState>) -> HostSnapshot {
    state.host.snapshot()
}

#[tauri::command]
pub fn set_allow_incoming(state: State<'_, AppState>, value: bool) -> Result<(), String> {
    state.update_config(|config| config.allow_incoming = value)?;
    state.host.set_allow_incoming(value);
    Ok(())
}

/// 校验中转服务器地址形状，避免把无法连接的值写进本机配置。
fn validate_signal_url(url: &str) -> Result<(), String> {
    let rest = url.strip_prefix("ws://").or_else(|| url.strip_prefix("wss://")).unwrap_or("");
    if rest.is_empty() || rest.starts_with('/') || rest.chars().any(char::is_whitespace) {
        return Err("中转服务器地址需以 ws:// 或 wss:// 开头".to_owned());
    }
    Ok(())
}

#[tauri::command]
pub fn set_signal_url(state: State<'_, AppState>, url: String) -> Result<String, String> {
    let normalized = normalize_signal_url(&url);
    validate_signal_url(&normalized)?;
    state.update_config(|config| config.signal_url = normalized.clone())?;
    state.host.set_signal_url(normalized.clone());
    Ok(normalized)
}

#[tauri::command]
pub fn disconnect_active(state: State<'_, AppState>) {
    state.host.disconnect_active();
}

#[tauri::command]
pub fn permission_status() -> PermissionStatus {
    permissions::status()
}

#[tauri::command]
pub fn request_permission(kind: String) -> Result<(), String> {
    permissions::request(&kind)
}

#[tauri::command]
pub fn open_permission_settings(kind: String) -> Result<(), String> {
    permissions::open_settings(&kind)
}
