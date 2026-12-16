//! 视频解码器抽象与平台实现选择。

use anyhow::Result;
use tz_capture::I420Frame;

#[cfg(target_os = "windows")]
pub mod mf;
pub mod openh264;
#[cfg(target_os = "macos")]
pub mod vt;

pub trait VideoDecoder: Send {
    fn decode(&mut self, annexb: &[u8]) -> Result<Option<I420Frame>>;
}

/// 按平台优先创建硬件解码器，失败时回退 OpenH264。
pub fn create_decoder(force_software: bool) -> Result<Box<dyn VideoDecoder>> {
    #[cfg(target_os = "macos")]
    if !force_software {
        match crate::decode::vt::VtDecoder::new() {
            Ok(decoder) => {
                tracing::info!("使用 VideoToolbox 硬件解码");
                return Ok(Box::new(decoder));
            }
            Err(e) => tracing::warn!(error = %e, "VideoToolbox 解码不可用，回退 OpenH264"),
        }
    }
    #[cfg(target_os = "windows")]
    if !force_software {
        match crate::decode::mf::MfDecoder::new() {
            Ok(decoder) => {
                tracing::info!("使用 Media Foundation 硬件解码");
                return Ok(Box::new(decoder));
            }
            Err(e) => tracing::warn!(error = %e, "Media Foundation 解码不可用，回退 OpenH264"),
        }
    }
    let _ = force_software;
    Ok(Box::new(openh264::OpenH264Decoder::new()?))
}
