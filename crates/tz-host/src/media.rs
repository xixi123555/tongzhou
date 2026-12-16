//! 被控端视频管线：采集 → H.264 编码 → WebRTC 媒体轨道。
//!
//! 采集/编码在独立线程运行，编码帧经有界通道交给异步写入任务；轨道写入由
//! `TrackLocalStaticSample` 完成 RTP 打包。画质切换只改变码率与产出帧率，不重建采集器。

use anyhow::{anyhow, Context, Result};
use bytes::Bytes;
use rtc::media::Sample;
use rtc::rtp_transceiver::PayloadType;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::sync::oneshot;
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
    fps: u32,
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
    options: MediaOptions,
) -> Result<MediaSession> {
    let shutdown = Arc::new(AtomicBool::new(false));
    let force_idr = Arc::new(AtomicBool::new(true));
    let quality = Arc::new(AtomicU8::new(quality_to_u8(initial_quality)));
    let control =
        MediaControl { shutdown: shutdown.clone(), force_idr: force_idr.clone(), quality: quality.clone() };
    let (frames_tx, mut frames_rx) = mpsc::channel::<EncodedPacket>(6);
    let (ready_tx, ready_rx) = oneshot::channel::<Result<(), String>>();
    let shutdown_thread = shutdown.clone();
    let force_idr_thread = force_idr.clone();
    let quality_thread = quality.clone();

    let thread = std::thread::Builder::new()
        .name("tz-host-media".into())
        .spawn(move || {
            let init = (|| -> Result<(Box<dyn ScreenCapturer>, Box<dyn VideoEncoder>)> {
                let capturer = create_capturer(options.synthetic)?;
                let screen = capturer.screen_info();
                let (fps, bitrate) = quality_params(initial_quality);
                let encoder_settings = EncoderSettings {
                    width: screen.target_width,
                    height: screen.target_height,
                    fps,
                    bitrate,
                    force_software: options.force_software,
                };
                let encoder = create_encoder(&encoder_settings).context("创建视频编码器失败")?;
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
            let mut last_encoded = None::<Instant>;
            let mut last_idr = Instant::now() - Duration::from_secs(10);
            while !shutdown_thread.load(Ordering::SeqCst) {
                let current_quality = u8_to_quality(quality_thread.load(Ordering::SeqCst));
                if current_quality != applied_quality {
                    let (_, bitrate) = quality_params(current_quality);
                    if let Err(error) = encoder.set_bitrate(bitrate) {
                        tracing::warn!(%error, "切换视频码率失败");
                    }
                    applied_quality = current_quality;
                    force_idr_thread.store(true, Ordering::SeqCst);
                    tracing::info!(quality = quality_label(current_quality), bitrate, "被控端应用画质设置");
                }
                let (target_fps, _) = quality_params(current_quality);
                let min_interval = Duration::from_micros(1_000_000 / target_fps.max(1) as u64);
                if let Some(last) = last_encoded {
                    if last.elapsed() < min_interval {
                        // 画质切到更低帧率时通过跳帧实现；不重建编码器。
                        match capturer.next_frame(Duration::from_millis(8)) {
                            Ok(_) => continue,
                            Err(error) => {
                                tracing::warn!(%error, "采集帧失败");
                                std::thread::sleep(Duration::from_millis(50));
                                continue;
                            }
                        }
                    }
                }
                match capturer.next_frame(Duration::from_millis(16)) {
                    Ok(Some(frame)) => {
                        last_encoded = Some(Instant::now());
                        let periodic = last_idr.elapsed() >= Duration::from_secs(2);
                        let force = force_idr_thread.swap(false, Ordering::SeqCst) || periodic;
                        match encoder.encode(&frame, force) {
                            Ok(Some(encoded)) => {
                                if encoded.is_idr {
                                    last_idr = Instant::now();
                                }
                                if frames_tx
                                    .try_send(EncodedPacket { data: encoded.data, fps: target_fps })
                                    .is_err()
                                {
                                    // 接收端跟不上时新帧被丢弃（通道保留旧帧）；无论这帧是否正好
                                    // 是关键帧，都要标记补发关键帧，避免 request_keyframe 被吞掉。
                                    force_idr_thread.store(true, Ordering::SeqCst);
                                }
                            }
                            Ok(None) => {}
                            Err(error) => {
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
    let writer = tokio::spawn(async move {
        while let Some(packet) = frames_rx.recv().await {
            let duration = Duration::from_micros(1_000_000 / packet.fps.max(1) as u64);
            let sample = Sample { data: Bytes::from(packet.data), duration, ..Sample::new(Instant::now()) };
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
        QualityPreset::Smooth => (30, 1_500_000),
        QualityPreset::Hd => (60, 6_000_000),
        QualityPreset::Original => (60, 12_000_000),
        QualityPreset::Auto | QualityPreset::Unspecified => (60, 4_000_000),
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
}
