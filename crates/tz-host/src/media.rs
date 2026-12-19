//! 被控端视频管线：采集 → H.264 编码 → WebRTC 媒体轨道。
//!
//! 采集/编码在独立线程运行，编码帧经“只保留最新一帧”的槽位交给异步写入任务；轨道
//! 写入由 `TrackLocalStaticSample` 完成 RTP 打包。画质切换只改变码率与产出帧率，不重建采集器。

use crate::adaptive::{effective_bitrate, effective_fps, NetworkEstimate};
use anyhow::{anyhow, Context, Result};
use bytes::Bytes;
use rtc::media::Sample;
use rtc::rtp_transceiver::PayloadType;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, Notify};
use tz_capture::{create_capturer, ScreenCapturer};
use tz_codec::{create_encoder, EncoderSettings, VideoEncoder};
use tz_types::tz::transport::v1::QualityPreset;
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;

#[derive(Clone, Copy)]
pub(crate) struct MediaOptions {
    pub synthetic: bool,
    pub force_software: bool,
}

struct EncodedPacket {
    data: Vec<u8>,
    captured_at: Instant,
}

/// 实时视频的发件箱：新帧覆盖尚未送出的旧帧，永不堆积过期画面。
struct LatestValue<T> {
    pending: Mutex<Option<T>>,
    ready: Notify,
}

impl<T> LatestValue<T> {
    fn new() -> Self {
        Self { pending: Mutex::new(None), ready: Notify::new() }
    }

    fn put(&self, value: T) -> Option<T> {
        let mut guard = self.pending.lock().unwrap_or_else(|error| error.into_inner());
        let replaced = guard.replace(value);
        self.ready.notify_one();
        replaced
    }

    async fn take(&self) -> T {
        loop {
            // 先注册 waiter 再查槽位，避免生产者恰好在这两步之间唤醒后丢失通知。
            let notified = self.ready.notified();
            let value = {
                let mut guard = self.pending.lock().unwrap_or_else(|error| error.into_inner());
                guard.take()
            };
            if let Some(value) = value {
                return value;
            }
            notified.await;
        }
    }
}

struct MediaControl {
    shutdown: Arc<AtomicBool>,
    force_idr: Arc<AtomicBool>,
    quality: Arc<AtomicU8>,
}

pub(crate) struct MediaSession {
    control: MediaControl,
    writer: Option<tokio::task::JoinHandle<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MediaSession {
    pub fn set_quality(&self, preset: QualityPreset) {
        self.control.quality.store(quality_to_u8(preset), Ordering::SeqCst);
        self.control.force_idr.store(true, Ordering::SeqCst);
    }

    pub fn request_keyframe(&self) {
        self.control.force_idr.store(true, Ordering::SeqCst);
    }

    pub async fn stop(&mut self) {
        self.control.shutdown.store(true, Ordering::SeqCst);
        if let Some(writer) = self.writer.take() {
            writer.abort();
        }
        if let Some(thread) = self.thread.take() {
            let join = tokio::task::spawn_blocking(move || {
                let _ = thread.join();
            });
            // 采集/编码线程卡死时不能无限阻塞会话槽，超时后放弃等待（线程最终由进程回收）。
            if tokio::time::timeout(Duration::from_secs(5), join).await.is_err() {
                tracing::warn!("采集编码线程 5 秒内未退出，已放弃等待并释放会话槽");
            }
        }
    }
}

impl Drop for MediaSession {
    fn drop(&mut self) {
        self.control.shutdown.store(true, Ordering::SeqCst);
        if let Some(writer) = self.writer.take() {
            writer.abort();
        }
    }
}

pub(crate) async fn start_media(
    track: Arc<TrackLocalStaticSample>,
    ssrc: u32,
    payload_type: PayloadType,
    initial_quality: QualityPreset,
    network: NetworkEstimate,
    options: MediaOptions,
) -> Result<MediaSession> {
    let shutdown = Arc::new(AtomicBool::new(false));
    let force_idr = Arc::new(AtomicBool::new(true));
    let quality = Arc::new(AtomicU8::new(quality_to_u8(initial_quality)));
    let control =
        MediaControl { shutdown: shutdown.clone(), force_idr: force_idr.clone(), quality: quality.clone() };
    let frames = Arc::new(LatestValue::<EncodedPacket>::new());
    let (ready_tx, ready_rx) = oneshot::channel::<Result<(), String>>();
    let shutdown_thread = shutdown.clone();
    let force_idr_thread = force_idr.clone();
    let quality_thread = quality.clone();
    let frames_thread = frames.clone();

    let thread = std::thread::Builder::new()
        .name("tz-host-media".into())
        .spawn(move || {
            let init = (|| -> Result<(Box<dyn ScreenCapturer>, Box<dyn VideoEncoder>)> {
                // Windows 上 Intel 硬件编码 MFT 与带 VIDEO_SUPPORT 的 D3D11 视频设备
                // 同进程创建时，先建设备会让 ActivateObject 返回 E_UNEXPECTED。
                // 因此先用只读 DXGI 探测拿到尺寸、创建编码器，再创建 Windows 采集器。
                #[cfg(target_os = "windows")]
                let (screen, existing_capturer) = if options.synthetic {
                    let capturer = create_capturer(true)?;
                    let screen = capturer.screen_info();
                    (screen, Some(capturer))
                } else {
                    (tz_capture::primary_screen_info().context("探测 Windows 主屏尺寸失败")?, None)
                };
                #[cfg(not(target_os = "windows"))]
                let (screen, existing_capturer) = {
                    let capturer = create_capturer(options.synthetic)?;
                    let screen = capturer.screen_info();
                    (screen, Some(capturer))
                };
                let (preset_fps, max_bitrate) = quality_params(initial_quality);
                let bitrate = effective_bitrate(max_bitrate, network.load(Ordering::Relaxed));
                let fps = effective_fps(preset_fps, bitrate);
                let encoder_settings = EncoderSettings {
                    width: screen.target_width,
                    height: screen.target_height,
                    fps,
                    bitrate,
                    force_software: options.force_software,
                };
                let encoder = create_encoder(&encoder_settings).context("创建视频编码器失败")?;
                let capturer = match existing_capturer {
                    Some(capturer) => capturer,
                    None => create_capturer(options.synthetic)?,
                };
                let actual = capturer.screen_info();
                if actual.target_width != screen.target_width || actual.target_height != screen.target_height
                {
                    anyhow::bail!(
                        "编码器与采集器目标尺寸不一致: {}x{} != {}x{}",
                        actual.target_width,
                        actual.target_height,
                        screen.target_width,
                        screen.target_height
                    );
                }
                Ok((capturer, encoder))
            })();
            let (mut capturer, mut encoder) = match init {
                Ok(parts) => {
                    let _ = ready_tx.send(Ok(()));
                    parts
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(error.to_string()));
                    return;
                }
            };

            let mut applied_quality = initial_quality;
            let mut applied_bitrate =
                effective_bitrate(quality_params(initial_quality).1, network.load(Ordering::Relaxed));
            let mut applied_fps = effective_fps(quality_params(initial_quality).0, applied_bitrate);
            let mut last_encoded = None::<Instant>;
            let mut last_idr = Instant::now() - Duration::from_secs(10);
            let mut last_adaptation = Instant::now();
            let mut stats_at = Instant::now();
            let mut captured_frames = 0_u64;
            let mut encoded_frames = 0_u64;
            let mut replaced_frames = 0_u64;
            let mut encode_errors = 0_u64;
            let mut encoded_bytes = 0_u64;
            let mut capture_time_us = 0_u64;
            let mut encode_time_us = 0_u64;
            while !shutdown_thread.load(Ordering::SeqCst) {
                let current_quality = u8_to_quality(quality_thread.load(Ordering::SeqCst));
                let quality_changed = current_quality != applied_quality;
                if quality_changed || last_adaptation.elapsed() >= Duration::from_millis(250) {
                    let (preset_fps, max_bitrate) = quality_params(current_quality);
                    let estimate = network.load(Ordering::Relaxed);
                    let next_bitrate = effective_bitrate(max_bitrate, estimate);
                    let next_fps = effective_fps(preset_fps, next_bitrate);
                    let should_update_bitrate = quality_changed
                        || next_bitrate < applied_bitrate
                        || next_bitrate > applied_bitrate.saturating_add(applied_bitrate / 8);
                    if should_update_bitrate && next_bitrate != applied_bitrate {
                        if let Err(error) = encoder.set_bitrate(next_bitrate) {
                            tracing::warn!(%error, "切换视频码率失败");
                        }
                        applied_bitrate = next_bitrate;
                        tracing::debug!(bitrate = applied_bitrate, estimate, "视频码率自适应");
                    }
                    if quality_changed || next_fps != applied_fps {
                        applied_fps = next_fps;
                        force_idr_thread.store(true, Ordering::SeqCst);
                        tracing::info!(
                            quality = quality_label(current_quality),
                            bitrate = applied_bitrate,
                            fps = applied_fps,
                            "被控端应用画质设置"
                        );
                    }
                    applied_quality = current_quality;
                    last_adaptation = Instant::now();
                }
                let min_interval = Duration::from_micros(1_000_000 / applied_fps.max(1) as u64);
                if let Some(last) = last_encoded {
                    if let Some(remaining) = min_interval.checked_sub(last.elapsed()) {
                        // 只等剩余帧间隔，不能通过再取一帧并丢弃来“等待”：DXGI 会在
                        // 这段时间交付下一帧，被丢掉后就只能隔帧编码，60fps 目标会掉到 30fps。
                        std::thread::sleep(remaining);
                        continue;
                    }
                }
                let capture_started = Instant::now();
                match capturer.next_capture_frame(Duration::from_millis(16)) {
                    Ok(Some(frame)) => {
                        let captured_at = Instant::now();
                        capture_time_us += capture_started.elapsed().as_micros() as u64;
                        captured_frames += 1;
                        last_encoded = Some(captured_at);
                        let periodic = last_idr.elapsed() >= Duration::from_secs(5);
                        let force = force_idr_thread.swap(false, Ordering::SeqCst) || periodic;
                        let encode_started = Instant::now();
                        let encoded = encoder.encode_capture(&frame, force);
                        encode_time_us += encode_started.elapsed().as_micros() as u64;
                        match encoded {
                            Ok(Some(encoded)) => {
                                if encoded.is_idr {
                                    last_idr = Instant::now();
                                }
                                // 覆盖掉未发出的旧帧是正常背压：始终保留最新画面，不为每次覆盖
                                // 强制关键帧，否则会形成“拥塞→关键帧→更拥塞”的循环。
                                encoded_frames += 1;
                                encoded_bytes += encoded.data.len() as u64;
                                if frames_thread
                                    .put(EncodedPacket { data: encoded.data, captured_at })
                                    .is_some()
                                {
                                    replaced_frames += 1;
                                }
                            }
                            Ok(None) => {}
                            Err(error) => {
                                encode_errors += 1;
                                tracing::warn!(%error, "编码视频帧失败");
                                force_idr_thread.store(true, Ordering::SeqCst);
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        tracing::warn!(%error, "采集帧失败");
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
                let window = stats_at.elapsed();
                if window >= Duration::from_secs(2) {
                    let seconds = window.as_secs_f64();
                    tracing::info!(
                        captured = captured_frames,
                        encoded = encoded_frames,
                        dropped_unsent = replaced_frames,
                        encode_errors,
                        capture_ms = capture_time_us as f64 / captured_frames.max(1) as f64 / 1000.0,
                        encode_ms = encode_time_us as f64 / encoded_frames.max(1) as f64 / 1000.0,
                        fps = encoded_frames as f64 / seconds,
                        kbps = encoded_bytes as f64 * 8.0 / seconds / 1000.0,
                        "媒体管线 2 秒窗口统计"
                    );
                    stats_at = Instant::now();
                    captured_frames = 0;
                    encoded_frames = 0;
                    replaced_frames = 0;
                    encode_errors = 0;
                    encoded_bytes = 0;
                    capture_time_us = 0;
                    encode_time_us = 0;
                }
            }
        })
        .context("启动采集编码线程失败")?;

    match tokio::time::timeout(Duration::from_secs(20), ready_rx).await {
        Ok(Ok(Ok(()))) => {}
        Ok(Ok(Err(message))) => {
            shutdown.store(true, Ordering::SeqCst);
            return Err(anyhow!(message));
        }
        Ok(Err(_)) => {
            shutdown.store(true, Ordering::SeqCst);
            return Err(anyhow!("采集线程提前退出"));
        }
        Err(_) => {
            shutdown.store(true, Ordering::SeqCst);
            return Err(anyhow!("采集器初始化超时，请检查屏幕录制权限"));
        }
    }

    let shutdown_writer = shutdown.clone();
    let frames_writer = frames.clone();
    let writer = tokio::spawn(async move {
        let initial_interval =
            Duration::from_micros(1_000_000 / quality_params(initial_quality).0.max(1) as u64);
        let mut previous_capture = None::<Instant>;
        loop {
            let packet = frames_writer.take().await;
            // RTP 的时间戳要按真实帧间隔推进。静止画面恢复后若仍按固定 60fps 模拟，
            // 浏览器 jitter buffer 会把一整串帧误判成突发包。
            let duration = previous_capture
                .map(|previous| packet.captured_at.saturating_duration_since(previous))
                .unwrap_or(initial_interval)
                .clamp(Duration::from_millis(1), Duration::from_secs(5));
            previous_capture = Some(packet.captured_at);
            let sample = Sample {
                data: Bytes::from(packet.data),
                timestamp: packet.captured_at,
                duration,
                ..Sample::new(packet.captured_at)
            };
            if let Err(error) = track.sample_writer(ssrc, payload_type).write_sample(&sample).await {
                tracing::warn!(%error, "写入 WebRTC 视频样本失败");
                // 结束采集线程，否则帧通道无人接收后采集编码会空转烧 CPU。
                shutdown_writer.store(true, Ordering::SeqCst);
                break;
            }
        }
    });

    Ok(MediaSession { control, writer: Some(writer), thread: Some(thread) })
}

/// 画质档位对应的（最大 fps，初始码率 bps）。
pub(crate) const fn quality_params(preset: QualityPreset) -> (u32, u32) {
    match preset {
        QualityPreset::Smooth => (30, 3_000_000),
        QualityPreset::Hd => (60, 10_000_000),
        QualityPreset::Original => (60, 20_000_000),
        QualityPreset::Auto | QualityPreset::Unspecified => (60, 8_000_000),
    }
}

fn quality_to_u8(preset: QualityPreset) -> u8 {
    match preset {
        QualityPreset::Smooth => 2,
        QualityPreset::Hd => 3,
        QualityPreset::Original => 4,
        QualityPreset::Auto | QualityPreset::Unspecified => 1,
    }
}

fn u8_to_quality(value: u8) -> QualityPreset {
    match value {
        2 => QualityPreset::Smooth,
        3 => QualityPreset::Hd,
        4 => QualityPreset::Original,
        _ => QualityPreset::Auto,
    }
}

/// 画质档位的中文名，仅用于日志。
pub(crate) const fn quality_label(preset: QualityPreset) -> &'static str {
    match preset {
        QualityPreset::Smooth => "流畅",
        QualityPreset::Hd => "高清",
        QualityPreset::Original => "原画",
        QualityPreset::Auto | QualityPreset::Unspecified => "自动",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_mapping_roundtrips() {
        assert_eq!(u8_to_quality(quality_to_u8(QualityPreset::Auto)), QualityPreset::Auto);
        assert_eq!(u8_to_quality(quality_to_u8(QualityPreset::Smooth)), QualityPreset::Smooth);
        assert_eq!(u8_to_quality(quality_to_u8(QualityPreset::Hd)), QualityPreset::Hd);
        assert_eq!(u8_to_quality(quality_to_u8(QualityPreset::Original)), QualityPreset::Original);
    }

    #[test]
    fn quality_params_are_ordered() {
        let (smooth_fps, smooth_bps) = quality_params(QualityPreset::Smooth);
        let (hd_fps, hd_bps) = quality_params(QualityPreset::Hd);
        assert!(smooth_fps <= hd_fps);
        assert!(smooth_bps < hd_bps);
    }

    #[tokio::test]
    async fn latest_value_replaces_unsent_frames() {
        let slot = LatestValue::new();
        assert!(slot.put(1).is_none());
        assert_eq!(slot.put(2), Some(1));
        assert_eq!(slot.take().await, 2);
        assert!(slot.put(3).is_none());
    }
}
