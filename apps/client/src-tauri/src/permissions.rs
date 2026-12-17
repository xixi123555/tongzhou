//! macOS 屏幕录制/辅助功能权限检查、请求与系统设置跳转；其他平台视为无需授权。
//!
//! 被控端真正开始采集/注入时才需要权限，因此桌面端启动不强制弹窗，由界面提示按需授权。

use serde::Serialize;
#[cfg(target_os = "macos")]
use std::process::Command;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionStatus {
    pub platform: &'static str,
    pub screen_recording: bool,
    pub accessibility: bool,
}

pub fn status() -> PermissionStatus {
    #[cfg(target_os = "macos")]
    {
        PermissionStatus {
            platform: "macos",
            screen_recording: tz_capture::screen_capture_permission_ok(),
            accessibility: tz_input::input_permission_ok(),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        PermissionStatus { platform: "other", screen_recording: true, accessibility: true }
    }
}

pub fn request(kind: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        match kind {
            "screenRecording" => {
                let _ = tz_capture::macos::ensure_screen_capture_permission(true);
                Ok(())
            }
            "accessibility" => {
                let _ = tz_input::inject_macos::ensure_accessibility_permission(true);
                Ok(())
            }
            other => Err(format!("未知权限类型：{other}")),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = kind;
        Ok(())
    }
}

pub fn open_settings(kind: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let pane = match kind {
            "screenRecording" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
            }
            "accessibility" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
            other => return Err(format!("未知权限类型：{other}")),
        };
        Command::new("open").arg(pane).status().map_err(|error| format!("打开系统设置失败：{error}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = kind;
        Ok(())
    }
}
