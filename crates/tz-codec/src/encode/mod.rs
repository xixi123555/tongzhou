//! 视频编码器抽象与平台实现选择。

use anyhow::Result;
use tz_capture::{EncodedFrame, I420Frame};

#[cfg(target_os = "windows")]
pub mod mf;
pub mod openh264;
#[cfg(target_os = "macos")]
pub mod vt;

#[derive(Debug, Clone)]
pub struct EncoderSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
    pub force_software: bool,
}

/// 统一输出 Annex-B H.264；IDR 帧前必须带 SPS/PPS。
pub trait VideoEncoder: Send {
    fn encode(&mut self, frame: &I420Frame, force_idr: bool) -> Result<Option<EncodedFrame>>;
    fn set_bitrate(&mut self, bps: u32) -> Result<()>;
}

/// 优先硬件编码（M6），不可用或强制软件时回退 OpenH264。
pub fn create_encoder(settings: &EncoderSettings) -> Result<Box<dyn VideoEncoder>> {
    #[cfg(target_os = "macos")]
    if !settings.force_software {
        match crate::encode::vt::VtEncoder::new(settings) {
            Ok(encoder) => {
                tracing::info!("使用 VideoToolbox 硬件编码");
                return Ok(Box::new(encoder));
            }
            Err(e) => tracing::warn!(error = %e, "VideoToolbox 不可用，回退 OpenH264"),
        }
    }
    #[cfg(target_os = "windows")]
    if !settings.force_software {
        match crate::encode::mf::MfEncoder::new(settings) {
            Ok(encoder) => {
                tracing::info!("使用 Media Foundation 硬件编码");
                return Ok(Box::new(encoder));
            }
            Err(e) => tracing::warn!(error = %e, "Media Foundation 硬件编码不可用，回退 OpenH264"),
        }
    }
    #[cfg(target_os = "windows")]
    let _ = settings.force_software;
    #[cfg(target_os = "macos")]
    let _ = settings.force_software;
    Ok(Box::new(openh264::OpenH264Encoder::new(settings)?))
}
