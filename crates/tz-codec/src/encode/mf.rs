//! Media Foundation 硬件编码（M6 占位：当前总是返回不可用，由调用方回退 OpenH264）。

use super::{EncoderSettings, VideoEncoder};
use anyhow::{bail, Result};
use tz_capture::{EncodedFrame, I420Frame};

pub struct MfEncoder;

impl MfEncoder {
    pub fn new(_settings: &EncoderSettings) -> Result<Self> {
        bail!("Media Foundation 编码尚未启用")
    }
}

impl VideoEncoder for MfEncoder {
    fn encode(&mut self, _frame: &I420Frame, _force_idr: bool) -> Result<Option<EncodedFrame>> {
        bail!("Media Foundation 编码尚未启用")
    }

    fn set_bitrate(&mut self, _bps: u32) -> Result<()> {
        bail!("Media Foundation 编码尚未启用")
    }
}
