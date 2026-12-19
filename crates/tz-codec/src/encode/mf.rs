//! Windows Media Foundation 硬件 H.264 编码器（NV12 输入，优先硬件 MFT）。
//!
//! 原实现是占位符，会稳定回退到 OpenH264 软件编码，导致 Windows 被控端每秒只能
//! 产出个位数帧。这里直接驱动硬件编码 MFT，并保留上层 `VideoEncoder` 接口；无法创建
//! 或编码失败时由 `create_encoder` 回退到 OpenH264。

use super::{EncoderSettings, VideoEncoder};
use anyhow::{anyhow, bail, Context, Result};
use std::mem::ManuallyDrop;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use tz_capture::{EncodedFrame, I420Frame, Nv12Frame};
use windows::core::Interface;
use windows::core::VARIANT;
use windows::Win32::Media::MediaFoundation::IMFAsyncCallback_Impl;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED};

/// Media Foundation 在 Intel 驱动上不会向同步 `GetEvent` 投递事件，必须先挂
/// `BeginGetEvent` 回调。回调线程只把事件类型送进 channel，解析与消费留在编码线程。
#[windows::core::implement(IMFAsyncCallback)]
struct MfEventCallback {
    generator: IMFMediaEventGenerator,
    sender: Sender<i32>,
}

// Media Foundation 的异步回调可能在其 MTA 工作线程调用；generator 本身也是 MTA 对象。
unsafe impl Send for MfEventCallback {}
unsafe impl Sync for MfEventCallback {}

impl IMFAsyncCallback_Impl for MfEventCallback_Impl {
    fn GetParameters(&self, flags: *mut u32, queue: *mut u32) -> windows::core::Result<()> {
        // 回调不做重活，不应阻塞 MFT；放系统多线程回调队列即可。
        unsafe {
            *flags = MFASYNC_BLOCKING_CALLBACK;
            *queue = MFASYNC_CALLBACK_QUEUE_MULTITHREADED;
        }
        Ok(())
    }

    fn Invoke(&self, result: Option<&IMFAsyncResult>) -> windows::core::Result<()> {
        let Some(result) = result else {
            tracing::warn!("MFT 异步回调没有 result");
            let _ = self.sender.send(MEError.0);
            return Ok(());
        };
        let event = match unsafe { self.generator.EndGetEvent(result) } {
            Ok(event) => event,
            Err(error) => {
                tracing::warn!(%error, "MFT EndGetEvent 失败");
                let _ = self.sender.send(MEError.0);
                return Err(error);
            }
        };
        let kind = match unsafe { event.GetStatus() } {
            Ok(status) if status.is_err() => MEError.0,
            Ok(_) => match unsafe { event.GetType() } {
                Ok(kind) => kind as i32,
                Err(error) => {
                    tracing::warn!(%error, "MFT GetType 失败");
                    MEError.0
                }
            },
            Err(error) => {
                tracing::warn!(%error, "MFT GetStatus 失败");
                MEError.0
            }
        };
        tracing::debug!(kind, "MFT 异步事件回调");
        let _ = self.sender.send(kind);
        Ok(())
    }
}

pub struct MfEncoder {
    transform: IMFTransform,
    events: IMFMediaEventGenerator,
    callback: IMFAsyncCallback,
    receiver: Receiver<i32>,
    event_armed: bool,
    codec: ICodecAPI,
    _activate: IMFActivate,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u32,
    frame: i64,
    need_input: usize,
    have_output: usize,
    provides_samples: bool,
    max_buffer_bytes: usize,
    parameter_sets: Vec<u8>,
    asynchronous: bool,
    _runtime: MfRuntime,
}

struct MfRuntime {
    com_initialized: bool,
}

impl MfRuntime {
    fn open() -> Result<Self> {
        let com_initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }.context("MFStartup 失败")?;
        Ok(Self { com_initialized })
    }
}

impl Drop for MfRuntime {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            if self.com_initialized {
                CoUninitialize();
            }
        }
    }
}

impl MfEncoder {
    pub fn new(settings: &EncoderSettings) -> Result<Self> {
        ensure_even(settings.width, settings.height)?;
        let runtime = MfRuntime::open()?;
        let built = (|| -> Result<Self> {
            let (activate, transform) = activate_hardware_encoder()?;
            let attributes = unsafe { transform.GetAttributes() }
                .map_err(|error| anyhow!("读取 MFT 属性失败: {error}"))?;
            let asynchronous = unsafe { attributes.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) } != 0;
            if asynchronous {
                unsafe { attributes.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1) }
                    .map_err(|error| anyhow!("解锁异步 MFT 失败: {error}"))?;
            }
            let _ = unsafe { attributes.SetUINT32(&MF_LOW_LATENCY, 1) };
            let codec: ICodecAPI =
                transform.cast().map_err(|error| anyhow!("MFT 不支持 ICodecAPI: {error}"))?;
            unsafe {
                let _ = codec.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
                let _ = codec.SetValue(
                    &CODECAPI_AVEncCommonRateControlMode,
                    &VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32),
                );
                let _ = codec.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(settings.bitrate));
                let _ = codec.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &VARIANT::from(0_u32));
                let _ = codec.SetValue(
                    &CODECAPI_AVEncMPVGOPSize,
                    &VARIANT::from(settings.fps.max(1).saturating_mul(5)),
                );
            }

            let output = video_type(settings.width, settings.height, settings.fps, MFVideoFormat_H264)
                .context("创建 H.264 输出媒体类型失败")?;
            unsafe { output.SetUINT32(&MF_MT_AVG_BITRATE, settings.bitrate) }
                .map_err(|error| anyhow!("设置 H.264 平均码率失败: {error}"))?;
            let _ = unsafe { output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32) };
            unsafe { transform.SetOutputType(0, &output, 0) }
                .map_err(|error| anyhow!("设置 H.264 输出类型失败: {error}"))?;

            let input = video_type(settings.width, settings.height, settings.fps, MFVideoFormat_NV12)
                .context("创建 NV12 输入媒体类型失败")?;
            unsafe { transform.SetInputType(0, &input, 0) }
                .map_err(|error| anyhow!("设置 NV12 输入类型失败: {error}"))?;

            let info = unsafe { transform.GetOutputStreamInfo(0) }
                .map_err(|error| anyhow!("读取编码器输出信息失败: {error}"))?;
            let provides_samples = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
            let max_buffer_bytes = (settings.width as usize)
                .checked_mul(settings.height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
                .ok_or_else(|| anyhow!("编码器输出缓冲区尺寸溢出"))?
                .max(4 * 1024 * 1024);
            if !provides_samples && (info.cbSize == 0 || info.cbSize as usize > max_buffer_bytes) {
                bail!("硬件编码器输出缓冲区大小异常: {}", info.cbSize);
            }

            let events: IMFMediaEventGenerator =
                transform.cast().map_err(|error| anyhow!("MFT 不支持媒体事件: {error}"))?;
            let (sender, receiver) = mpsc::channel();
            let callback_impl = MfEventCallback { generator: events.clone(), sender };
            let callback: IMFAsyncCallback = callback_impl.into();
            unsafe {
                // Intel 的 HMFT 要求在 BEGIN_STREAMING 之前就把事件请求挂上；只在
                // GetEvent 被调用时才挂会永远收不到 NeedInput（Chromium 同样顺序）。
                if asynchronous {
                    events
                        .BeginGetEvent(&callback, None)
                        .map_err(|error| anyhow!("挂起 MFT 异步事件失败: {error}"))?;
                }
                transform
                    .ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0)
                    .map_err(|error| anyhow!("清空编码器状态失败: {error}"))?;
                transform
                    .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                    .map_err(|error| anyhow!("启动编码器失败: {error}"))?;
                transform
                    .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                    .map_err(|error| anyhow!("开始编码流失败: {error}"))?;
            }
            tracing::info!(
                asynchronous,
                width = settings.width,
                height = settings.height,
                "已创建 Media Foundation 硬件编码器"
            );
            Ok(Self {
                transform,
                events,
                callback,
                receiver,
                event_armed: asynchronous,
                codec,
                _activate: activate,
                width: settings.width,
                height: settings.height,
                fps: settings.fps.max(1),
                bitrate: settings.bitrate,
                frame: 0,
                need_input: 0,
                have_output: 0,
                provides_samples,
                max_buffer_bytes,
                parameter_sets: Vec::new(),
                asynchronous,
                _runtime: runtime,
            })
        })();
        built
    }

    fn wait_for_event(&mut self, want_output: bool) -> Result<()> {
        let deadline = Instant::now() + Duration::from_millis(1000);
        while if want_output { self.have_output == 0 } else { self.need_input == 0 } {
            if !self.event_armed {
                unsafe { self.events.BeginGetEvent(&self.callback, None) }
                    .map_err(|error| anyhow!("挂起 MFT 异步事件失败: {error}"))?;
                self.event_armed = true;
            }
            let now = Instant::now();
            if now >= deadline {
                bail!("等待硬件编码器响应超时");
            }
            let wait = (deadline - now).min(Duration::from_millis(20));
            match self.receiver.recv_timeout(wait) {
                Ok(kind) => {
                    self.event_armed = false;
                    match kind {
                        k if k == METransformNeedInput.0 => self.need_input += 1,
                        k if k == METransformHaveOutput.0 => self.have_output += 1,
                        k if k == MEError.0 => bail!("编码器报告 MEError"),
                        _ => tracing::debug!(kind = kind, "忽略 MFT 事件"),
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => bail!("硬件编码器事件通道已断开"),
            }
        }
        if want_output {
            self.have_output -= 1;
        } else {
            self.need_input -= 1;
        }
        Ok(())
    }

    fn take_output(&mut self) -> Result<Option<(Vec<u8>, bool)>> {
        for attempt in 0..4 {
            let own = if self.provides_samples {
                None
            } else {
                let info = unsafe { self.transform.GetOutputStreamInfo(0) }
                    .map_err(|error| anyhow!("读取输出缓冲区信息失败: {error}"))?;
                if info.cbSize == 0 || info.cbSize as usize > self.max_buffer_bytes {
                    bail!("编码器输出缓冲区大小异常: {}", info.cbSize);
                }
                let buffer = unsafe { MFCreateMemoryBuffer(info.cbSize) }
                    .map_err(|error| anyhow!("创建输出缓冲区失败: {error}"))?;
                let sample =
                    unsafe { MFCreateSample() }.map_err(|error| anyhow!("创建输出样本失败: {error}"))?;
                unsafe { sample.AddBuffer(&buffer) }
                    .map_err(|error| anyhow!("添加输出缓冲区失败: {error}"))?;
                Some(sample)
            };
            let mut output = MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(own.clone()),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            };
            let mut status = 0;
            let result =
                unsafe { self.transform.ProcessOutput(0, std::slice::from_mut(&mut output), &mut status) };
            let sample = ManuallyDrop::into_inner(output.pSample).or(own);
            drop(ManuallyDrop::into_inner(output.pEvents));
            if let Err(error) = result {
                if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT {
                    return Ok(None);
                }
                if error.code() == MF_E_TRANSFORM_STREAM_CHANGE {
                    // Intel HMFT 在吃下第一帧后会切换输出类型，并把 sequence header 放在
                    // 新类型的 MF_MT_MPEG_SEQUENCE_HEADER 里。按 Chromium 的流程，重设类型后
                    // 本次不取输出，等 MFT 的下一个 HaveOutput 事件再继续。
                    let available = unsafe { self.transform.GetOutputAvailableType(0, 0) }
                        .map_err(|error| anyhow!("读取硬件编码器新输出类型失败: {error}"))?;
                    unsafe { self.transform.SetOutputType(0, &available, 0) }
                        .map_err(|error| anyhow!("设置硬件编码器新输出类型失败: {error}"))?;
                    self.parameter_sets = read_parameter_sets(&self.transform);
                    tracing::debug!(parameter_sets = self.parameter_sets.len(), "已重设硬件编码器输出类型");
                    if attempt == 3 {
                        bail!("硬件编码器连续四次报告流变化");
                    }
                    // 设置新类型后，HMFT 会重新发一个 HaveOutput；等它到了再取输出。
                    self.wait_for_event(true)?;
                    continue;
                }
                return Err(anyhow!("ProcessOutput 失败: {error}"));
            }
            let Some(sample) = sample else {
                bail!("硬件编码器没有返回输出样本");
            };
            let data = sample_bytes(&sample, self.max_buffer_bytes)?;
            if data.is_empty() {
                return Ok(None);
            }
            if self.parameter_sets.is_empty() {
                // 部分驱动在开始出帧后才把 sequence header 写进输出媒体类型。
                self.parameter_sets = read_parameter_sets(&self.transform);
            }
            let is_idr = contains_idr(&data);
            let data = if is_annex_b(&data) {
                // 部分 Intel 驱动在输出样本里不重复 SPS/PPS；补上后 WebRTC 才能独立解关键帧。
                if is_idr && !contains_sps(&data) && !self.parameter_sets.is_empty() {
                    let mut with_params = self.parameter_sets.clone();
                    with_params.extend_from_slice(&data);
                    with_params
                } else {
                    data
                }
            } else {
                // Microsoft H.264 MFT 的某些驱动以 AVCC 长度前缀输出。
                let converted =
                    avcc_to_annex_b(&data, 4).ok_or_else(|| anyhow!("无法解析硬件编码器输出的 AVCC 样本"))?;
                if is_idr && !self.parameter_sets.is_empty() && !contains_sps(&converted) {
                    let mut with_params = self.parameter_sets.clone();
                    with_params.extend_from_slice(&converted);
                    with_params
                } else {
                    converted
                }
            };
            return Ok(Some((data, is_idr)));
        }
        unreachable!("take_output loop always returns")
    }
}

// Media Foundation 对象创建在该采集编码线程上并只由该线程使用；这里为满足
// `VideoEncoder: Send` 的接口约束而声明可移动，MTA 编码器本身也允许跨线程调用。
unsafe impl Send for MfEncoder {}

impl MfEncoder {
    fn ensure_dimensions(&self, width: u32, height: u32) -> Result<()> {
        if width != self.width || height != self.height {
            bail!("硬件编码器尺寸变化: 期望 {}x{}, 收到 {}x{}", self.width, self.height, width, height);
        }
        Ok(())
    }

    /// 直接消费紧凑 NV12。Windows 采集线程经 GPU 得到 NV12 后走这条路，不经过 I420。
    fn encode_nv12_contiguous(
        &mut self,
        width: u32,
        height: u32,
        nv12: &[u8],
        capture_us: u64,
        force_idr: bool,
    ) -> Result<Option<EncodedFrame>> {
        self.ensure_dimensions(width, height)?;
        let length = self.width as usize * self.height as usize * 3 / 2;
        if nv12.len() < length {
            bail!("NV12 帧数据长度无效: {} < {length}", nv12.len());
        }
        if self.asynchronous {
            self.wait_for_event(false)?;
        }
        if force_idr {
            unsafe {
                self.codec
                    .SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1_u32))
                    .map_err(|error| anyhow!("请求关键帧失败: {error}"))?;
            }
        }
        unsafe {
            let buffer = MFCreateMemoryBuffer(length as u32)
                .map_err(|error| anyhow!("创建 NV12 输入缓冲失败: {error}"))?;
            let mut pointer = std::ptr::null_mut();
            let mut capacity = 0u32;
            buffer
                .Lock(&mut pointer, Some(&mut capacity), None)
                .map_err(|error| anyhow!("锁定 NV12 输入缓冲失败: {error}"))?;
            if pointer.is_null() || (capacity as usize) < length {
                let _ = buffer.Unlock();
                bail!("NV12 输入缓冲容量不足");
            }
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), pointer, length);
            buffer.Unlock().map_err(|error| anyhow!("解锁 NV12 输入缓冲失败: {error}"))?;
            buffer.SetCurrentLength(length as u32).map_err(|error| anyhow!("设置输入长度失败: {error}"))?;
            let sample = MFCreateSample().map_err(|error| anyhow!("创建输入样本失败: {error}"))?;
            sample.AddBuffer(&buffer).map_err(|error| anyhow!("添加输入缓冲失败: {error}"))?;
            let duration = 10_000_000i64 / i64::from(self.fps.max(1));
            sample
                .SetSampleTime(self.frame * duration)
                .map_err(|error| anyhow!("设置样本时间失败: {error}"))?;
            sample.SetSampleDuration(duration).map_err(|error| anyhow!("设置样本时长失败: {error}"))?;
            self.transform
                .ProcessInput(0, &sample, 0)
                .map_err(|error| anyhow!("硬件编码 ProcessInput 失败: {error}"))?;
            self.frame += 1;
        }
        if self.asynchronous {
            self.wait_for_event(true)?;
        }
        let Some((data, is_idr)) = self.take_output()? else { return Ok(None) };
        Ok(Some(EncodedFrame {
            frame_id: self.frame as u64,
            capture_us,
            is_idr,
            width: self.width,
            height: self.height,
            data,
        }))
    }
}

impl VideoEncoder for MfEncoder {
    fn encode(&mut self, frame: &I420Frame, force_idr: bool) -> Result<Option<EncodedFrame>> {
        if frame.width != self.width || frame.height != self.height {
            bail!(
                "硬件编码器尺寸变化: 期望 {}x{}, 收到 {}x{}",
                self.width,
                self.height,
                frame.width,
                frame.height
            );
        }
        if !frame.validate() {
            bail!("I420 帧数据长度无效");
        }
        let length = self.width as usize * self.height as usize * 3 / 2;
        let mut nv12 = vec![0u8; length];
        i420_to_nv12(frame, &mut nv12);
        self.encode_nv12_contiguous(frame.width, frame.height, &nv12, frame.capture_us, force_idr)
    }

    fn encode_nv12(&mut self, frame: &Nv12Frame, force_idr: bool) -> Result<Option<EncodedFrame>> {
        if !frame.validate() {
            bail!("NV12 帧数据长度无效");
        }
        self.encode_nv12_contiguous(frame.width, frame.height, &frame.data, frame.capture_us, force_idr)
    }

    fn set_bitrate(&mut self, bps: u32) -> Result<()> {
        if bps == self.bitrate {
            return Ok(());
        }
        unsafe {
            self.codec
                .SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(bps))
                .map_err(|error| anyhow!("运行时调整硬件码率失败: {error}"))?;
        }
        self.bitrate = bps;
        Ok(())
    }
}

impl Drop for MfEncoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self._activate.ShutdownObject();
        }
    }
}

fn activate_hardware_encoder() -> Result<(IMFActivate, IMFTransform)> {
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
    let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
    let mut entries: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
            Some(&input),
            Some(&output),
            &mut entries,
            &mut count,
        )
    }
    .map_err(|error| anyhow!("MFTEnumEx 失败: {error}"))?;
    if entries.is_null() || count == 0 {
        if !entries.is_null() {
            unsafe { CoTaskMemFree(Some(entries.cast())) };
        }
        bail!("没有可用的硬件 H.264 编码 MFT");
    }
    let slice = unsafe { std::slice::from_raw_parts_mut(entries, count as usize) };
    let candidates: Vec<IMFActivate> = slice.iter_mut().filter_map(Option::take).collect();
    unsafe { CoTaskMemFree(Some(entries.cast())) };
    let mut last_error = None;
    for (index, activate) in candidates.into_iter().enumerate() {
        // 某些 Intel 驱动会在首选 MFT 激活失败时仍提供可用的后续候选，逐个尝试而不是只看第一个。
        let activated: windows::core::Result<IMFTransform> = unsafe { activate.ActivateObject() };
        match activated {
            Ok(transform) => return Ok((activate, transform)),
            Err(error) => {
                tracing::warn!(index, %error, "候选硬件编码 MFT 激活失败");
                let _ = unsafe { activate.ShutdownObject() };
                last_error = Some(error);
            }
        }
    }
    match last_error {
        Some(error) => Err(anyhow!("激活硬件编码 MFT 失败: {error}")),
        None => bail!("没有可用的硬件 H.264 编码 MFT"),
    }
}

fn ensure_even(width: u32, height: u32) -> Result<()> {
    if width < 16 || height < 16 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        bail!("硬件编码器要求至少 16x16 且宽高为偶数: {width}x{height}");
    }
    Ok(())
}

fn video_type(width: u32, height: u32, fps: u32, subtype: windows::core::GUID) -> Result<IMFMediaType> {
    let media_type = unsafe { MFCreateMediaType() }.map_err(|error| anyhow!("创建媒体类型失败: {error}"))?;
    unsafe {
        media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media_type.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        media_type.SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(width) << 32) | u64::from(height))?;
        media_type.SetUINT64(&MF_MT_FRAME_RATE, (u64::from(fps.max(1)) << 32) | 1)?;
        media_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1_u64 << 32) | 1)?;
        media_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    }
    Ok(media_type)
}

fn i420_to_nv12(frame: &I420Frame, out: &mut [u8]) {
    let width = frame.width as usize;
    let height = frame.height as usize;
    let y_len = width * height;
    out[..y_len].copy_from_slice(&frame.y);
    let chroma_width = width / 2;
    for row in 0..height / 2 {
        let dst = y_len + row * width;
        let u = row * chroma_width;
        let v = u;
        for col in 0..chroma_width {
            out[dst + col * 2] = frame.u[u + col];
            out[dst + col * 2 + 1] = frame.v[v + col];
        }
    }
}

fn read_parameter_sets(transform: &IMFTransform) -> Vec<u8> {
    let Ok(output_type) = (unsafe { transform.GetOutputCurrentType(0) }) else { return Vec::new() };
    let Ok(size) = (unsafe { output_type.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) }) else {
        return Vec::new();
    };
    if size == 0 || size > 16 * 1024 {
        return Vec::new();
    }
    let mut blob = vec![0u8; size as usize];
    let mut read = 0u32;
    if unsafe { output_type.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut blob, Some(&mut read)) }.is_err() {
        return Vec::new();
    }
    blob.truncate(read as usize);
    if is_annex_b(&blob) {
        blob
    } else {
        avcc_to_annex_b(&blob, 4).unwrap_or_default()
    }
}

fn sample_bytes(sample: &IMFSample, max_bytes: usize) -> Result<Vec<u8>> {
    let total = unsafe { sample.GetTotalLength() }.map_err(|error| anyhow!("读取样本长度失败: {error}"))?;
    if total == 0 || total as usize > max_bytes {
        bail!("硬件编码输出样本为空或超过上限: {total}");
    }
    let buffer = unsafe { sample.ConvertToContiguousBuffer() }
        .map_err(|error| anyhow!("转换输出缓冲失败: {error}"))?;
    let mut pointer = std::ptr::null_mut();
    let mut capacity = 0u32;
    let mut length = 0u32;
    unsafe { buffer.Lock(&mut pointer, Some(&mut capacity), Some(&mut length)) }
        .map_err(|error| anyhow!("锁定输出缓冲失败: {error}"))?;
    let result = if pointer.is_null() || length > capacity || length as usize > max_bytes {
        Err(anyhow!("输出缓冲无效: length={length}, capacity={capacity}"))
    } else {
        Ok(unsafe { std::slice::from_raw_parts(pointer, length as usize) }.to_vec())
    };
    let unlock = unsafe { buffer.Unlock() };
    result.and_then(|data| {
        unlock.map_err(|error| anyhow!("解锁输出缓冲失败: {error}"))?;
        Ok(data)
    })
}

fn is_annex_b(data: &[u8]) -> bool {
    data.starts_with(&[0, 0, 1]) || data.starts_with(&[0, 0, 0, 1])
}

fn avcc_to_annex_b(data: &[u8], length_size: usize) -> Option<Vec<u8>> {
    if !(1..=4).contains(&length_size) {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() + 32);
    let mut offset = 0usize;
    while offset + length_size <= data.len() {
        let mut length = 0usize;
        for byte in &data[offset..offset + length_size] {
            length = (length << 8) | *byte as usize;
        }
        offset += length_size;
        if length == 0 || offset + length > data.len() {
            return None;
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&data[offset..offset + length]);
        offset += length;
    }
    (offset == data.len()).then_some(out)
}

fn contains_nal_type(data: &[u8], wanted: u8) -> bool {
    let mut index = 0usize;
    while index + 4 <= data.len() {
        if data[index..].starts_with(&[0, 0, 0, 1]) {
            index += 4;
        } else if data[index..].starts_with(&[0, 0, 1]) {
            index += 3;
        } else {
            index += 1;
            continue;
        }
        if index < data.len() && data[index] & 0x1f == wanted {
            return true;
        }
    }
    false
}

fn contains_idr(data: &[u8]) -> bool {
    if is_annex_b(data) {
        contains_nal_type(data, 5)
    } else if let Some(annexb) = avcc_to_annex_b(data, 4) {
        contains_nal_type(&annexb, 5)
    } else {
        false
    }
}

fn contains_sps(data: &[u8]) -> bool {
    contains_nal_type(data, 7)
}
