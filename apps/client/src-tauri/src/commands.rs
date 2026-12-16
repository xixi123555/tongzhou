//! 桌面端暴露给前端（控制端 + 本机设备卡片）的 Tauri 命令。

use crate::permissions::{self, PermissionStatus};
use crate::state::AppState;
use tauri::State;
use tz_host::HostSnapshot;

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
