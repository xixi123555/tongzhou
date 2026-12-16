//! macOS 主屏采集：ScreenCaptureKit 直接输出缩放后的 NV12。

use crate::convert::nv12_to_i420;
use crate::frame::{monotonic_us, target_dimensions, I420Frame, ScreenInfo};
use crate::ScreenCapturer;
use anyhow::{anyhow, bail, Context, Result};
use core_graphics::display::CGDisplay;
use screencapturekit::cm::SCFrameStatus;
use screencapturekit::prelude::*;
use std::sync::mpsc::{sync_channel, Receiver, TrySendError};
use std::time::Duration;

extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

/// 启动时检查并按需触发 macOS“屏幕录制”授权提示。
pub fn ensure_screen_capture_permission(prompt: bool) -> bool {
    unsafe {
        if prompt {
            CGRequestScreenCaptureAccess()
        } else {
            CGPreflightScreenCaptureAccess()
        }
    }
}

pub struct MacCapturer {
    stream: SCStream,
    rx: Receiver<I420Frame>,
    info: ScreenInfo,
}

impl MacCapturer {
    pub fn new() -> Result<Self> {
        let content = SCShareableContent::get()
            .map_err(|e| anyhow!("无法获取可共享屏幕内容（可能未授权屏幕录制）: {e}"))?;
        let main_display = CGDisplay::main();
        let main_display_id = main_display.id;
        let mut displays = content.displays();
        let display = displays
            .iter()
            .position(|d| d.display_id() == main_display_id)
            .map(|index| displays.swap_remove(index))
            .or_else(|| displays.into_iter().next())
            .ok_or_else(|| anyhow!("未找到主显示器"))?;
        // SCDisplay.width()/height() 是逻辑点尺寸；编码按物理像素裁到 1080p 以内。
        let physical_width = main_display.pixels_wide() as u32;
        let physical_height = main_display.pixels_high() as u32;
        let source_width = if physical_width > 0 { physical_width } else { display.width() };
        let source_height = if physical_height > 0 { physical_height } else { display.height() };
        if source_width == 0 || source_height == 0 {
            bail!("主显示器尺寸无效: {source_width}x{source_height}");
        }
        let (target_width, target_height) = target_dimensions(source_width, source_height);
        let filter = SCContentFilter::create()
            .with_display(&display)
            .with_excluding_windows(&[])
            .build()
            .map_err(|e| anyhow!("创建屏幕采集过滤器失败: {e}"))?;
        let frame_interval = CMTime::new(1, 60);
        let config = SCStreamConfiguration::new()
            .with_width(target_width)
            .with_height(target_height)
            .with_pixel_format(PixelFormat::YCbCr_420v)
            .with_shows_cursor(false)
            .with_queue_depth(3)
            .with_minimum_frame_interval(&frame_interval);

        let (tx, rx) = sync_channel::<I420Frame>(2);
        let mut stream =
            SCStream::new(&filter, &config).map_err(|e| anyhow!("创建 ScreenCaptureKit 流失败: {e}"))?;
        stream
            .add_output_handler(
                move |sample: CMSampleBuffer, output_type: SCStreamOutputType| {
                    if output_type != SCStreamOutputType::Screen {
                        return;
                    }
                    if sample.frame_status() != Some(SCFrameStatus::Complete) {
                        return;
                    }
                    let Some(buffer) = sample.pixel_buffer() else {
                        return;
                    };
                    let Ok(guard) = buffer.lock(screencapturekit::cv::CVPixelBufferLockFlags::READ_ONLY)
                    else {
                        return;
                    };
                    if guard.plane_count() < 2 {
                        return;
                    }
                    let width = guard.width_of_plane(0) as u32;
                    let height = guard.height_of_plane(0) as u32;
                    // SAFETY: guard 在回调作用域内一直持有只读锁，平面数据不会在此期间失效。
                    let (Some(y_plane), Some(uv_plane)) =
                        (unsafe { guard.plane_data(0) }, unsafe { guard.plane_data(1) })
                    else {
                        return;
                    };
                    let y_stride = guard.bytes_per_row_of_plane(0);
                    let uv_stride = guard.bytes_per_row_of_plane(1);
                    if let Ok(frame) =
                        nv12_to_i420(y_plane, uv_plane, y_stride, uv_stride, width, height, monotonic_us())
                    {
                        // 回调线程不能阻塞：队列满时丢弃当前帧，下一次采集会覆盖旧画面。
                        match tx.try_send(frame) {
                            Ok(()) | Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {}
                        }
                    }
                },
                SCStreamOutputType::Screen,
            )
            .map_err(|e| anyhow!("注册 ScreenCaptureKit 输出回调失败: {e}"))?;
        stream.start_capture().context("启动 ScreenCaptureKit 流失败")?;

        let logical_width = main_display.bounds().size.width.max(1.0);
        let info = ScreenInfo {
            source_width,
            source_height,
            target_width,
            target_height,
            scale_factor: source_width as f32 / logical_width as f32,
        };
        tracing::info!(?info, "ScreenCaptureKit 采集已启动");
        Ok(Self { stream, rx, info })
    }
}

impl ScreenCapturer for MacCapturer {
    fn next_frame(&mut self, timeout: Duration) -> Result<Option<I420Frame>> {
        match self.rx.recv_timeout(timeout) {
            Ok(frame) => Ok(Some(frame)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                bail!("ScreenCaptureKit 采集回调已停止")
            }
        }
    }

    fn screen_info(&self) -> ScreenInfo {
        self.info
    }
}

impl Drop for MacCapturer {
    fn drop(&mut self) {
        let _ = self.stream.stop_capture();
    }
}
