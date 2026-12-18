//! 视频编码器抽象与平台实现选择。

use anyhow::Result;
use tz_capture::{CaptureFrame, EncodedFrame, I420Frame, Nv12Frame};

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

    /// 媒体线程的首选入口：硬件编码器可直接消费 NV12，避免 I420→NV12 的额外整帧转换。
    fn encode_capture(&mut self, frame: &CaptureFrame, force_idr: bool) -> Result<Option<EncodedFrame>> {
        match frame {
            CaptureFrame::I420(frame) => self.encode(frame, force_idr),
            CaptureFrame::Nv12(frame) => self.encode_nv12(frame, force_idr),
        }
    }

    /// 默认实现把 NV12 拆成 I420；仅支持 I420 的编码器无需改动即可继续工作。
    fn encode_nv12(&mut self, frame: &Nv12Frame, force_idr: bool) -> Result<Option<EncodedFrame>> {
        let i420 = tz_capture::nv12_frame_to_i420(frame)?;
        self.encode(&i420, force_idr)
    }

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
