//! 合成测试图案采集器，无屏幕环境下跑通完整媒体/网络链路。

use crate::frame::{monotonic_us, I420Frame, ScreenInfo};
use crate::ScreenCapturer;
use anyhow::Result;
use std::time::{Duration, Instant};

pub struct SyntheticCapturer {
    width: u32,
    height: u32,
    fps: u32,
    frame_index: u64,
    start: Instant,
}

impl SyntheticCapturer {
    pub fn new(width: u32, height: u32, fps: u32) -> Self {
        let (w, h) = (width & !1, height & !1);
        Self { width: w.max(2), height: h.max(2), fps: fps.max(1), frame_index: 0, start: Instant::now() }
    }

    fn render(&self, frame_index: u64) -> I420Frame {
        let w = self.width as usize;
        let h = self.height as usize;
        let cw = w / 2;
        let ch = h / 2;
        let mut y = vec![0u8; w * h];
        let t = (frame_index % self.fps as u64) as usize;
        for row in 0..h {
            // 横向滚动亮条 + 竖向渐变，画面每帧都变化，编码器不会全部跳过。
            let base = ((row * 255 / h.max(1)) ^ (t * 7)) as u8;
            let start = row * w;
            for col in 0..w {
                let stripe = if ((col + t * 6) / 48).is_multiple_of(2) { 70 } else { 0 };
                y[start + col] = base.wrapping_add(stripe as u8);
            }
        }
        let u = vec![96u8.wrapping_add((t * 3) as u8); cw * ch];
        let v = vec![150u8; cw * ch];
        I420Frame::new(self.width, self.height, y, u, v, monotonic_us())
    }
}

impl ScreenCapturer for SyntheticCapturer {
    fn next_frame(&mut self, _timeout: Duration) -> Result<Option<I420Frame>> {
        let interval = Duration::from_secs_f64(1.0 / self.fps as f64);
        let target = self.start + interval * self.frame_index as u32;
        let now = Instant::now();
        if target > now {
            std::thread::sleep(target - now);
        } else if self.frame_index > 0 {
            // 消费端落后时跳过已经过期的帧，避免积压。
            let behind = now.duration_since(target).as_nanos() as u64;
            let step_ns = interval.as_nanos() as u64;
            self.frame_index += behind / step_ns.max(1);
        }
        let frame = self.render(self.frame_index);
        self.frame_index += 1;
        Ok(Some(frame))
    }

    fn screen_info(&self) -> ScreenInfo {
        ScreenInfo {
            source_width: self.width,
            source_height: self.height,
            target_width: self.width,
            target_height: self.height,
            scale_factor: 1.0,
        }
    }
}
