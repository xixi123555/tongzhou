//! OpenH264 软件编码器（源码编译并自动启用 nasm 汇编）。

use super::{EncoderSettings, VideoEncoder};
use anyhow::{anyhow, Result};
use openh264::encoder::{
    BitRate, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, RateControlMode, UsageType,
};
use openh264::formats::YUVSource;
use openh264::OpenH264API;
use openh264_sys2::{SBitrateInfo, ENCODER_OPTION_BITRATE, SPATIAL_LAYER_ALL};
use tz_capture::{EncodedFrame, I420Frame};

struct FrameYuv<'a>(&'a I420Frame);

impl YUVSource for FrameYuv<'_> {
    fn dimensions(&self) -> (usize, usize) {
        (self.0.width as usize, self.0.height as usize)
    }

    fn strides(&self) -> (usize, usize, usize) {
        let w = self.0.width as usize;
        (w, w / 2, w / 2)
    }

    fn y(&self) -> &[u8] {
        &self.0.y
    }

    fn u(&self) -> &[u8] {
        &self.0.u
    }

    fn v(&self) -> &[u8] {
        &self.0.v
    }
}

pub struct OpenH264Encoder {
    inner: Encoder,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u32,
    force_idr: bool,
    encoded_any: bool,
    frame_counter: u64,
}

impl OpenH264Encoder {
    pub fn new(settings: &EncoderSettings) -> Result<Self> {
        let inner = build_encoder(settings.width, settings.height, settings.fps, settings.bitrate)?;
        Ok(Self {
            inner,
            width: settings.width,
            height: settings.height,
            fps: settings.fps,
            bitrate: settings.bitrate,
            force_idr: true,
            encoded_any: false,
            frame_counter: 0,
        })
    }

    fn rebuild(&mut self) -> Result<()> {
        self.inner = build_encoder(self.width, self.height, self.fps, self.bitrate)?;
        self.encoded_any = false;
        self.force_idr = true;
        Ok(())
    }
}

fn build_encoder(width: u32, height: u32, fps: u32, bitrate: u32) -> Result<Encoder> {
    let threads = std::thread::available_parallelism().map(|n| n.get().min(4)).unwrap_or(1) as u16;
    let config = EncoderConfig::new()
        .usage_type(UsageType::ScreenContentRealTime)
        .rate_control_mode(RateControlMode::Bitrate)
        .bitrate(BitRate::from_bps(bitrate.max(100_000)))
        .max_frame_rate(FrameRate::from_hz(fps.max(1) as f32))
        .num_threads(threads)
        .intra_frame_period(IntraFramePeriod::from_num_frames(0))
        // Bitrate 模式下必须允许跳帧，否则 OpenH264 无法把码率压在设定值内。
        .skip_frames(true);
    let api = OpenH264API::from_source();
    let encoder = Encoder::with_api_config(api, config)
        .map_err(|e| anyhow!("创建 OpenH264 编码器失败（{width}x{height}）: {e}"))?;
    Ok(encoder)
}

impl VideoEncoder for OpenH264Encoder {
    fn encode(&mut self, frame: &I420Frame, force_idr: bool) -> Result<Option<EncodedFrame>> {
        if frame.width != self.width || frame.height != self.height {
            self.width = frame.width;
            self.height = frame.height;
            self.rebuild()?;
        }
        if (force_idr || self.force_idr) && self.encoded_any {
            self.inner.force_intra_frame();
        }
        self.force_idr = false;
        let yuv = FrameYuv(frame);
        let stream = self.inner.encode(&yuv).map_err(|e| anyhow!("OpenH264 编码失败: {e}"))?;
        let is_idr = matches!(stream.frame_type(), openh264::encoder::FrameType::IDR);
        let data = stream.to_vec();
        self.encoded_any = true;
        if data.is_empty() {
            return Ok(None);
        }
        self.frame_counter += 1;
        Ok(Some(EncodedFrame {
            frame_id: self.frame_counter,
            capture_us: frame.capture_us,
            is_idr,
            width: frame.width,
            height: frame.height,
            data,
        }))
    }

    fn set_bitrate(&mut self, bps: u32) -> Result<()> {
        if bps == self.bitrate {
            return Ok(());
        }
        let mut info = SBitrateInfo { iLayer: SPATIAL_LAYER_ALL, iBitrate: bps.min(i32::MAX as u32) as i32 };
        // openh264 crate 没暴露运行时改码率的封装，但 raw API 的 SetOption 是可用的。
        let status = unsafe {
            self.inner.raw_api().set_option(ENCODER_OPTION_BITRATE, (&mut info as *mut SBitrateInfo).cast())
        };
        if status == 0 {
            self.bitrate = bps;
            return Ok(());
        }
        self.bitrate = bps;
        self.rebuild()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::openh264::OpenH264Decoder;
    use crate::decode::VideoDecoder;

    fn test_frame(w: u32, h: u32, offset: u8) -> I420Frame {
        I420Frame::new(
            w,
            h,
            vec![80u8.wrapping_add(offset); (w * h) as usize],
            vec![128; ((w / 2) * (h / 2)) as usize],
            vec![128; ((w / 2) * (h / 2)) as usize],
            0,
        )
    }

    #[test]
    fn encode_then_decode_produces_frame_and_idr() {
        let settings =
            EncoderSettings { width: 160, height: 96, fps: 30, bitrate: 1_000_000, force_software: true };
        let mut encoder = OpenH264Encoder::new(&settings).unwrap();
        let first = encoder.encode(&test_frame(160, 96, 0), true).unwrap().unwrap();
        assert!(first.is_idr);
        assert!(first.data.windows(4).any(|w| w == [0, 0, 0, 1]));
        let second = encoder.encode(&test_frame(160, 96, 4), false).unwrap().unwrap();
        assert!(second.frame_id > first.frame_id);
        encoder.set_bitrate(600_000).unwrap();
        encoder.encode(&test_frame(160, 96, 8), false).unwrap();

        let mut decoder = OpenH264Decoder::new().unwrap();
        let decoded = decoder.decode(&first.data).unwrap();
        assert!(decoded.is_some());
    }
}
