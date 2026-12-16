//! macOS VideoToolbox 硬件解码：Annex-B -> AVCC，输出 CVPixelBuffer 转 I420。

use super::VideoDecoder;
use anyhow::{anyhow, bail, Result};
use apple_cf::cm::{CMBlockBuffer, CMFormatDescription, CMSampleBuffer};
use apple_cf::cv::{CVPixelBuffer, CVPixelBufferLockFlags};
use apple_cf::raw;
use std::ffi::c_void;
use std::ptr;
use std::sync::{Arc, Mutex};
use tz_capture::convert::{bgra_to_i420, nv12_to_i420};
use tz_capture::{monotonic_us, I420Frame};
use videotoolbox::decompression::DecompressionSession;
use videotoolbox::prelude::Codec;

const FOURCC_BGRA: u32 = 0x4247_5241;
const FOURCC_420V: u32 = 0x3432_3076;
const FOURCC_420F: u32 = 0x3432_3066;

pub struct VtDecoder {
    session: Option<DecompressionSession>,
    output: Arc<Mutex<Option<CVPixelBuffer>>>,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    frame_counter: u64,
}

impl VtDecoder {
    pub fn new() -> Result<Self> {
        if !DecompressionSession::is_hardware_decode_supported(Codec::H264) {
            bail!("当前机器没有 H.264 硬件解码器");
        }
        Ok(Self { session: None, output: Arc::new(Mutex::new(None)), sps: None, pps: None, frame_counter: 0 })
    }

    fn recreate_session(&mut self, parameter_sets: &[Vec<u8>]) -> Result<()> {
        let mut pointers: Vec<*const u8> = parameter_sets.iter().map(|set| set.as_ptr()).collect();
        let sizes: Vec<usize> = parameter_sets.iter().map(|set| set.len()).collect();
        let mut description_ptr: raw::CMFormatDescriptionRef = ptr::null_mut();
        let status = unsafe {
            raw::CMVideoFormatDescriptionCreateFromH264ParameterSets(
                ptr::null_mut(),
                parameter_sets.len(),
                pointers.as_mut_ptr(),
                sizes.as_ptr(),
                4,
                &mut description_ptr,
            )
        };
        if status != 0 || description_ptr.is_null() {
            bail!("创建 H.264 format description 失败: {status}");
        }
        let description = unsafe {
            CMFormatDescription::from_raw(description_ptr.cast_mut().cast::<c_void>())
                .ok_or_else(|| anyhow!("format description 为空"))?
        };
        let output = self.output.clone();
        let session = DecompressionSession::new(&description, move |frame| {
            if let Some(buffer) = frame.image_buffer {
                if let Ok(mut slot) = output.lock() {
                    *slot = Some(buffer);
                }
            }
        })
        .map_err(|e| anyhow!("创建 VideoToolbox 解码会话失败: {e:?}"))?;
        // 实时解码避免解码器为了多帧优化而攒帧，降低端到端延时。
        let _ = session.set_real_time(true);
        self.session = Some(session);
        Ok(())
    }
}

fn split_annexb_nals(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0usize;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push((i, 3usize));
            i += 3;
        } else if i + 4 <= data.len()
            && data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            starts.push((i, 4usize));
            i += 4;
        } else {
            i += 1;
        }
    }
    let mut nals = Vec::new();
    for (index, (start, prefix)) in starts.iter().enumerate() {
        let nal_start = start + prefix;
        let nal_end = starts.get(index + 1).map(|(next, _)| *next).unwrap_or(data.len());
        if nal_end > nal_start {
            nals.push(&data[nal_start..nal_end]);
        }
    }
    nals
}

fn nalu_type(nal: &[u8]) -> Option<u8> {
    nal.first().map(|b| b & 0x1f)
}

fn pixel_buffer_to_i420(buffer: &CVPixelBuffer, capture_us: u64) -> Result<I420Frame> {
    let guard = buffer
        .lock(CVPixelBufferLockFlags::READ_ONLY)
        .map_err(|e| anyhow!("锁定解码输出像素缓冲失败: {e}"))?;
    let width = guard.width() as u32;
    let height = guard.height() as u32;
    match guard.pixel_format() {
        FOURCC_420V | FOURCC_420F if guard.plane_count() >= 2 => {
            let y_clone;
            let uv_clone;
            // SAFETY: guard 在作用域内持有只读锁，平面数据不会失效。
            unsafe {
                y_clone = guard.plane_data(0).ok_or_else(|| anyhow!("缺少 Y 平面"))?.to_vec();
                uv_clone = guard.plane_data(1).ok_or_else(|| anyhow!("缺少 UV 平面"))?.to_vec();
            }
            let y_stride = guard.bytes_per_row_of_plane(0);
            let uv_stride = guard.bytes_per_row_of_plane(1);
            nv12_to_i420(&y_clone, &uv_clone, y_stride, uv_stride, width, height, capture_us)
        }
        FOURCC_420V | FOURCC_420F => bail!("NV12 像素缓冲缺少平面"),
        FOURCC_BGRA => {
            // SAFETY: guard 持有只读锁。
            let data = unsafe { guard.as_slice() }.ok_or_else(|| anyhow!("缺少 BGRA 数据"))?;
            bgra_to_i420(data, width, height, capture_us)
        }
        other => bail!("VideoToolbox 输出不支持的像素格式: 0x{other:08X}"),
    }
}

impl VideoDecoder for VtDecoder {
    fn decode(&mut self, annexb: &[u8]) -> Result<Option<I420Frame>> {
        let nals = split_annexb_nals(annexb);
        if nals.is_empty() {
            return Ok(None);
        }
        let mut params_changed = false;
        for nal in &nals {
            match nalu_type(nal) {
                Some(7) if self.sps.as_deref() != Some(*nal) => {
                    self.sps = Some(nal.to_vec());
                    params_changed = true;
                }
                Some(8) if self.pps.as_deref() != Some(*nal) => {
                    self.pps = Some(nal.to_vec());
                    params_changed = true;
                }
                Some(7) | Some(8) => {}
                _ => {}
            }
        }
        let (Some(sps), Some(pps)) = (self.sps.clone(), self.pps.clone()) else {
            // 还没有参数集，等待 IDR 帧里的 SPS/PPS。
            return Ok(None);
        };
        if self.session.is_none() || params_changed {
            self.recreate_session(&[sps.clone(), pps.clone()])?;
        }
        let mut avcc = Vec::new();
        for nal in &nals {
            if matches!(nalu_type(nal), Some(7) | Some(8)) {
                continue;
            }
            let len = nal.len() as u32;
            avcc.extend_from_slice(&len.to_be_bytes());
            avcc.extend_from_slice(nal);
        }
        if avcc.is_empty() {
            return Ok(None);
        }

        let mut block_ptr: raw::CMBlockBufferRef = ptr::null_mut();
        let status = unsafe {
            raw::CMBlockBufferCreateWithMemoryBlock(
                ptr::null_mut(),
                ptr::null_mut(),
                avcc.len(),
                ptr::null_mut(),
                ptr::null(),
                0,
                avcc.len(),
                0,
                &mut block_ptr,
            )
        };
        if status != 0 || block_ptr.is_null() {
            bail!("创建 CMBlockBuffer 失败: {status}");
        }
        let replace_status = unsafe {
            raw::CMBlockBufferReplaceDataBytes(avcc.as_ptr().cast::<c_void>(), block_ptr, 0, avcc.len())
        };
        if replace_status != 0 {
            // 包装后随作用域释放，避免泄漏。
            let _leak_guard = unsafe { CMBlockBuffer::from_raw(block_ptr.cast::<c_void>()) };
            bail!("写入 CMBlockBuffer 失败: {replace_status}");
        }
        let _block = unsafe {
            CMBlockBuffer::from_raw(block_ptr.cast::<c_void>())
                .ok_or_else(|| anyhow!("CMBlockBuffer 为空"))?
        };

        let parameter_sets = [sps, pps];
        let mut pointers: Vec<*const u8> = parameter_sets.iter().map(|set| set.as_ptr()).collect();
        let sizes: Vec<usize> = parameter_sets.iter().map(|set| set.len()).collect();
        let mut description_ptr: raw::CMFormatDescriptionRef = ptr::null_mut();
        let status = unsafe {
            raw::CMVideoFormatDescriptionCreateFromH264ParameterSets(
                ptr::null_mut(),
                parameter_sets.len(),
                pointers.as_mut_ptr(),
                sizes.as_ptr(),
                4,
                &mut description_ptr,
            )
        };
        if status != 0 || description_ptr.is_null() {
            bail!("创建 H.264 format description 失败: {status}");
        }
        let _description = unsafe {
            CMFormatDescription::from_raw(description_ptr.cast_mut().cast::<c_void>())
                .ok_or_else(|| anyhow!("format description 为空"))?
        };
        let now = raw::CMTime { value: self.frame_counter as i64, timescale: 60, flags: 1, epoch: 0 };
        self.frame_counter += 1;
        let invalid = raw::CMTime { value: 0, timescale: 0, flags: 0, epoch: 0 };
        let timing = raw::CMSampleTimingInfo {
            duration: invalid,
            presentationTimeStamp: now,
            decodeTimeStamp: invalid,
        };
        let sample_size = avcc.len();
        let mut sample_ptr: raw::CMSampleBufferRef = ptr::null_mut();
        let status = unsafe {
            raw::CMSampleBufferCreateReady(
                ptr::null_mut(),
                block_ptr,
                description_ptr,
                1,
                1,
                &timing,
                1,
                &sample_size,
                &mut sample_ptr,
            )
        };
        if status != 0 || sample_ptr.is_null() {
            bail!("创建 CMSampleBuffer 失败: {status}");
        }
        let sample = unsafe {
            CMSampleBuffer::from_raw(sample_ptr.cast::<c_void>())
                .ok_or_else(|| anyhow!("CMSampleBuffer 为空"))?
        };
        self.output.lock().unwrap().take();
        if let Err(e) = self.session.as_ref().unwrap().decode(&sample) {
            self.session = None;
            bail!("VideoToolbox 解码提交失败: {e:?}");
        }
        if let Err(e) = self.session.as_ref().unwrap().wait_for_async_frames() {
            self.session = None;
            bail!("等待 VideoToolbox 解码失败: {e:?}");
        }
        let Some(buffer) = self.output.lock().unwrap().take() else {
            return Ok(None);
        };
        Ok(Some(pixel_buffer_to_i420(&buffer, monotonic_us())?))
    }
}
