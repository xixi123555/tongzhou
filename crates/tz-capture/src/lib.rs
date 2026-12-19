//! 屏幕采集：按平台 feature 切分（macOS ScreenCaptureKit、Windows Graphics Capture/DXGI、Linux portal）。

pub mod convert;
pub mod frame;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod synthetic;
#[cfg(target_os = "windows")]
pub mod windows;
#[cfg(target_os = "windows")]
mod windows_video;
#[cfg(target_os = "windows")]
pub use windows::primary_screen_info;

pub use convert::{bgra_to_i420, i420_to_rgba, nv12_frame_to_i420, nv12_to_i420};
pub use frame::{
    monotonic_us, target_dimensions, CaptureFrame, EncodedFrame, I420Frame, Nv12Frame, ScreenInfo,
};

#[cfg(any(target_os = "macos", target_os = "windows"))]
use anyhow::Context;
use anyhow::Result;
use std::time::Duration;

/// 采集端阻塞等待下一帧；画面无变化时返回 `Ok(None)`。
pub trait ScreenCapturer: Send {
    fn next_frame(&mut self, timeout: Duration) -> Result<Option<I420Frame>>;

    /// 原生采集路径。Windows 可返回硬件处理器产出的 NV12，避免先转 I420、编码前再转回 NV12。
    fn next_capture_frame(&mut self, timeout: Duration) -> Result<Option<CaptureFrame>> {
        Ok(self.next_frame(timeout)?.map(CaptureFrame::I420))
    }

    fn screen_info(&self) -> ScreenInfo;
}

/// 按平台创建主屏采集器。`force_synthetic` 供测试/无屏幕环境使用；
/// 是否使用合成画面只能由调用方显式决定，避免生产被控端被环境变量切换成假画面。
pub fn create_capturer(force_synthetic: bool) -> Result<Box<dyn ScreenCapturer>> {
    if force_synthetic {
        return Ok(Box::new(synthetic::SyntheticCapturer::new(1280, 720, 60)));
    }

    #[cfg(target_os = "macos")]
    {
        let capturer = macos::MacCapturer::new()
            .context("初始化屏幕采集失败。请到“系统设置 > 隐私与安全性 > 屏幕录制”授权后重启应用")?;
        Ok(Box::new(capturer))
    }

    #[cfg(target_os = "windows")]
    {
        let capturer = windows::WindowsCapturer::new().context("初始化 DXGI 屏幕采集失败")?;
        Ok(Box::new(capturer))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        anyhow::bail!("当前平台不支持屏幕采集")
    }
}

/// 检查 macOS 屏幕录制权限（其他平台恒为 true）。
pub fn screen_capture_permission_ok() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::ensure_screen_capture_permission(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_capturer_produces_valid_changing_frames() {
        let mut capturer = synthetic::SyntheticCapturer::new(160, 96, 60);
        let info = capturer.screen_info();
        assert_eq!((info.target_width, info.target_height), (160, 96));
        let first = capturer.next_frame(Duration::from_millis(50)).expect("采集失败").expect("无帧");
        let second = capturer.next_frame(Duration::from_millis(50)).expect("采集失败").expect("无帧");
        assert!(first.validate());
        assert!(second.validate());
        assert_ne!(first.y, second.y, "合成画面应逐帧变化");
    }

    #[test]
    fn bgra_to_i420_produces_expected_planes() {
        let frame = bgra_to_i420(&[128u8; 8 * 6 * 4], 8, 6, 42).expect("转换失败");
        assert!(frame.validate());
        assert_eq!(frame.capture_us, 42);
        assert_eq!(frame.y.len(), 48);
        assert_eq!(frame.u.len(), 12);
        assert_eq!(frame.v.len(), 12);
    }

    #[test]
    fn nv12_to_i420_deinterleaves_uv() {
        let y = vec![16u8; 4 * 4];
        let uv = vec![128u8; 4 * 2];
        let frame = nv12_to_i420(&y, &uv, 4, 4, 4, 4, 7).expect("转换失败");
        assert!(frame.validate());
        assert_eq!(frame.y, y);
    }
}
