//! macOS VideoToolbox 硬件编码：压缩为 AVCC，再转成 Annex-B 输出。

use super::{EncoderSettings, VideoEncoder};
use anyhow::{anyhow, bail, Context, Result};
use apple_cf::cf::{AsCFType, CFDictionary, CFNumber, CFString};
use apple_cf::cm::CMTime;
use apple_cf::iosurface::{IOSurface, IOSurfaceLockOptions, PlaneProperties};
use std::ffi::c_void;
use std::ptr::copy_nonoverlapping;
use tz_capture::{EncodedFrame, I420Frame};
use videotoolbox::prelude::{Codec, CompressionSession, FrameProperties, HardwareAcceleration, ProfileLevel};

const FOURCC_420V: u32 = 0x3432_3076;

pub struct VtEncoder {
    session: CompressionSession,
    surface: IOSurface,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u32,
    frame_counter: u64,
}

impl VtEncoder {
    pub fn new(settings: &EncoderSettings) -> Result<Self> {
        let (session, surface) =
            build_session(settings.width, settings.height, settings.fps, settings.bitrate)?;
        Ok(Self {
            session,
            surface,
            width: settings.width,
            height: settings.height,
            fps: settings.fps.max(1),
            bitrate: settings.bitrate,
            frame_counter: 0,
        })
    }

    fn rebuild(&mut self) -> Result<()> {
        let (session, surface) = build_session(self.width, self.height, self.fps, self.bitrate)?;
        self.session = session;
        self.surface = surface;
        Ok(())
    }
}

fn build_session(width: u32, height: u32, fps: u32, bitrate: u32) -> Result<(CompressionSession, IOSurface)> {
    let mut last_error = None;
    let mut session = None;
    for profile in [ProfileLevel::H264HighAutoLevel, ProfileLevel::H264BaselineAutoLevel] {
        match CompressionSession::builder(width as i32, height as i32, Codec::H264)
            .with_real_time(true)
            .with_allow_frame_reordering(false)
            .with_average_bit_rate(bitrate as i32)
            .with_expected_frame_rate(fps as f64)
            .with_max_keyframe_interval(1_000_000)
            .with_low_latency_rate_control(true)
            .with_profile_level(profile)
            .with_hardware_acceleration(HardwareAcceleration::Required)
            .build()
        {
            Ok(built) => {
                session = Some(built);
                break;
            }
            Err(e) => last_error = Some(e),
        }
    }
    let session = session.ok_or_else(|| anyhow!("创建 VideoToolbox 编码会话失败: {:?}", last_error))?;
    let surface = create_surface(width, height).context("创建 NV12 IOSurface 失败")?;
    Ok((session, surface))
}

fn create_surface(width: u32, height: u32) -> Result<IOSurface> {
    let w = width as usize;
    let h = height as usize;
    let row_bytes = (w + 15) & !15;
    let y_size = row_bytes * h;
    let uv_size = row_bytes * (h / 2);
    let planes = [
        PlaneProperties {
            width: w,
            height: h,
            bytes_per_row: row_bytes,
            bytes_per_element: 1,
            offset: 0,
            size: y_size,
        },
        PlaneProperties {
            width: w / 2,
            height: h / 2,
            bytes_per_row: row_bytes,
            bytes_per_element: 2,
            offset: y_size,
            size: uv_size,
        },
    ];
    IOSurface::create_with_properties(w, h, FOURCC_420V, 1, row_bytes, y_size + uv_size, Some(&planes))
        .ok_or_else(|| anyhow!("IOSurface 创建返回空"))
}

fn fill_surface(surface: &IOSurface, frame: &I420Frame) -> Result<()> {
    let width = frame.width as usize;
    let height = frame.height as usize;
    let row_bytes = (width + 15) & !15;
    let chroma_width = width / 2;
    let chroma_height = height / 2;
    let mut guard =
        surface.lock(IOSurfaceLockOptions::NONE).map_err(|e| anyhow!("锁定 IOSurface 失败: {e}"))?;
    let y_ptr = guard.base_address_of_plane_mut(0).ok_or_else(|| anyhow!("IOSurface 缺少 Y 平面"))?;
    let uv_ptr = guard.base_address_of_plane_mut(1).ok_or_else(|| anyhow!("IOSurface 缺少 UV 平面"))?;
    if frame.y.len() < width * height
        || frame.u.len() < chroma_width * chroma_height
        || frame.v.len() < chroma_width * chroma_height
    {
        bail!("I420 帧尺寸与编码尺寸不一致");
    }
    // SAFETY: guard 持有写锁且两个平面指针有效；写入范围不越界。
    unsafe {
        for row in 0..height {
            copy_nonoverlapping(frame.y.as_ptr().add(row * width), y_ptr.add(row * row_bytes), width);
        }
        for row in 0..chroma_height {
            let dst = uv_ptr.add(row * row_bytes);
            for col in 0..chroma_width {
                *dst.add(col * 2) = frame.u[row * chroma_width + col];
                *dst.add(col * 2 + 1) = frame.v[row * chroma_width + col];
            }
        }
    }
    Ok(())
}

fn nalu_type(nal: &[u8]) -> Option<u8> {
    nal.first().map(|b| b & 0x1f)
}

fn extract_avcc_nals(data: &[u8], length_size: usize) -> Result<Vec<&[u8]>> {
    if !(1..=4).contains(&length_size) {
        bail!("不支持的 NAL 长度字段: {length_size}");
    }
    let mut nals = Vec::new();
    let mut offset = 0usize;
    while offset + length_size <= data.len() {
        let mut len = 0usize;
        for byte in &data[offset..offset + length_size] {
            len = (len << 8) | *byte as usize;
        }
        offset += length_size;
        if len == 0 || offset + len > data.len() {
            bail!("AVCC NAL 长度越界");
        }
        nals.push(&data[offset..offset + len]);
        offset += len;
    }
    if offset != data.len() {
        bail!("AVCC 数据尾部有多余字节");
    }
    Ok(nals)
}

fn push_annexb(out: &mut Vec<u8>, nal: &[u8]) {
    out.extend_from_slice(&[0, 0, 0, 1]);
    out.extend_from_slice(nal);
}

impl VideoEncoder for VtEncoder {
    fn encode(&mut self, frame: &I420Frame, force_idr: bool) -> Result<Option<EncodedFrame>> {
        if frame.width != self.width || frame.height != self.height {
            self.width = frame.width;
            self.height = frame.height;
            self.rebuild()?;
        }
        fill_surface(&self.surface, frame)?;
        let properties = FrameProperties::new().with_force_key_frame(force_idr);
        let presentation_time = CMTime::new(self.frame_counter as i64, self.fps as i32);
        let encoded = self
            .session
            .encode_with_properties(&self.surface, presentation_time, properties)
            .map_err(|e| anyhow!("VideoToolbox 编码失败: {e:?}"))?;
        self.frame_counter += 1;
        if encoded.data.is_empty() {
            return Ok(None);
        }
        let sample =
            encoded.cm_sample_buffer().ok_or_else(|| anyhow!("VideoToolbox 没有返回 sample buffer"))?;
        let description =
            sample.format_description().ok_or_else(|| anyhow!("VideoToolbox 输出缺少 format description"))?;
        let parameter_sets =
            description.video_parameter_sets().map_err(|status| anyhow!("读取 SPS/PPS 失败: {status}"))?;
        let frame_nals = extract_avcc_nals(&encoded.data, parameter_sets.nal_unit_header_length as usize)?;
        let is_idr = frame_nals.iter().any(|nal| nalu_type(nal) == Some(5));
        let mut annexb = Vec::new();
        if is_idr {
            for parameter_set in &parameter_sets.parameter_sets {
                push_annexb(&mut annexb, parameter_set);
            }
        }
        for nal in frame_nals {
            // 参数集已经在 IDR 前统一附带，避免样本里重复出现。
            if matches!(nalu_type(nal), Some(7) | Some(8)) {
                continue;
            }
            push_annexb(&mut annexb, nal);
        }
        Ok(Some(EncodedFrame {
            frame_id: self.frame_counter,
            capture_us: frame.capture_us,
            is_idr,
            width: frame.width,
            height: frame.height,
            data: annexb,
        }))
    }

    fn set_bitrate(&mut self, bps: u32) -> Result<()> {
        if bps == self.bitrate {
            return Ok(());
        }
        self.bitrate = bps;
        let Some(key) = (unsafe {
            CFString::from_raw_borrowed(
                videotoolbox::ffi::kVTCompressionPropertyKey_AverageBitRate as *const c_void as *mut c_void,
            )
        }) else {
            self.rebuild()?;
            return Ok(());
        };
        let value = CFNumber::from_i64(bps as i64);
        let pairs: [(&dyn AsCFType, &dyn AsCFType); 1] = [(&key, &value)];
        let dictionary = CFDictionary::from_pairs(&pairs);
        if self.session.set_properties(&dictionary).is_ok() {
            Ok(())
        } else {
            // 个别旧系统不支持运行时改码率，退回重建会话。
            self.rebuild()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::openh264::OpenH264Decoder;
    use crate::decode::vt::VtDecoder;
    use crate::decode::VideoDecoder;
    use crate::encode::openh264::OpenH264Encoder;

    fn mean_abs_diff(a: &I420Frame, b: &I420Frame) -> f64 {
        let mut total = 0f64;
        let mut count = 0usize;
        for (x, y) in a.y.iter().zip(&b.y) {
            total += (*x as f64 - *y as f64).abs();
            count += 1;
        }
        for (x, y) in a.u.iter().chain(&a.v).zip(b.u.iter().chain(&b.v)) {
            total += (*x as f64 - *y as f64).abs();
            count += 1;
        }
        total / count.max(1) as f64
    }

    fn test_frame(w: u32, h: u32) -> I420Frame {
        let mut y = vec![0u8; (w * h) as usize];
        for row in 0..h as usize {
            for col in 0..w as usize {
                y[row * w as usize + col] = ((col * 3 + row * 5) % 220 + 16) as u8;
            }
        }
        I420Frame::new(
            w,
            h,
            y,
            vec![128; ((w / 2) * (h / 2)) as usize],
            vec![128; ((w / 2) * (h / 2)) as usize],
            123,
        )
    }

    #[test]
    fn hardware_roundtrip_and_software_interop() {
        let settings =
            EncoderSettings { width: 320, height: 180, fps: 30, bitrate: 1_500_000, force_software: false };
        let Ok(mut encoder) = VtEncoder::new(&settings) else {
            eprintln!("当前环境没有 VideoToolbox 硬件编码器，跳过硬件测试");
            return;
        };
        eprintln!("VideoToolbox 硬件编码器已创建");
        let frame = test_frame(320, 180);
        let encoded = encoder.encode(&frame, true).unwrap().unwrap();
        assert!(encoded.is_idr);
        assert_eq!(&encoded.data[..4], &[0, 0, 0, 1]);
        let second = encoder.encode(&frame, false).unwrap().unwrap();
        encoder.set_bitrate(800_000).unwrap();
        let third = encoder.encode(&frame, false).unwrap().unwrap();
        assert!(!third.is_idr);
        assert!(encoder.encode(&frame, true).unwrap().unwrap().is_idr);

        // 硬件编码 -> 软件解码
        let mut sw_decoder = OpenH264Decoder::new().unwrap();
        let sw_first = sw_decoder.decode(&encoded.data).unwrap().unwrap();
        assert!(sw_decoder.decode(&second.data).unwrap().is_some());
        assert!(sw_decoder.decode(&third.data).unwrap().is_some());

        // 硬件编码 -> 硬件解码
        let Ok(mut vt_decoder) = VtDecoder::new() else {
            eprintln!("当前环境没有 VideoToolbox 硬件解码器，跳过解码测试");
            return;
        };
        eprintln!("VideoToolbox 硬件解码器已创建");
        let vt_first = vt_decoder.decode(&encoded.data).unwrap().unwrap();
        let diff = mean_abs_diff(&sw_first, &vt_first);
        eprintln!("硬解/软解平均色差: {diff:.2}");
        assert!(diff < 8.0, "硬解与软解颜色偏差过大: {diff}");
        assert!(vt_decoder.decode(&second.data).unwrap().is_some());
        assert!(vt_decoder.decode(&third.data).unwrap().is_some());

        // 软件编码 -> 硬件解码（参数集变化触发重建）
        let mut sw_encoder = OpenH264Encoder::new(&settings).unwrap();
        let sw_frame = sw_encoder.encode(&frame, true).unwrap().unwrap();
        assert!(vt_decoder.decode(&sw_frame.data).unwrap().is_some());
    }
}
