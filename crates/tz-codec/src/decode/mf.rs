//! Media Foundation 硬件解码（M6 占位：当前总是返回不可用，由调用方回退 OpenH264）。

use super::VideoDecoder;
use anyhow::{bail, Result};
use tz_capture::I420Frame;

pub struct MfDecoder;

impl MfDecoder {
    pub fn new() -> Result<Self> {
        bail!("Media Foundation 解码尚未启用")
    }
}

impl VideoDecoder for MfDecoder {
    fn decode(&mut self, _annexb: &[u8]) -> Result<Option<I420Frame>> {
        bail!("Media Foundation 解码尚未启用")
    }
}
