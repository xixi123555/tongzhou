//! 媒体管线中流转的帧结构和尺寸计算。

use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// 编码输出分辨率：长边不超过 1920、短边不超过 1200。
///
/// 1200 覆盖 16:10 屏幕和 1920×1200 的 Windows 桌面；此前短边被卡在 1080，
/// 会把原生 1920×1200 缩成 1728×1080，文字凭空变糊。
pub fn target_dimensions(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (2, 2);
    }
    let long = width.max(height) as f64;
    let short = width.min(height) as f64;
    let scale = (1920.0 / long).min(1200.0 / short).min(1.0);
    let w = (((width as f64 * scale).round() as u32).max(2)) & !1;
    let h = (((height as f64 * scale).round() as u32).max(2)) & !1;
    (w, h)
}

#[derive(Debug, Clone)]
pub struct I420Frame {
    pub width: u32,
    pub height: u32,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    /// 采集时刻（本机单调时钟，微秒）。
    pub capture_us: u64,
}

impl I420Frame {
    pub fn new(width: u32, height: u32, y: Vec<u8>, u: Vec<u8>, v: Vec<u8>, capture_us: u64) -> Self {
        Self { width, height, y, u, v, capture_us }
    }

    pub fn expected_sizes(width: u32, height: u32) -> (usize, usize) {
        let y = width as usize * height as usize;
        let uv = (width as usize / 2) * (height as usize / 2);
        (y, uv)
    }

    pub fn validate(&self) -> bool {
        if self.width < 2
            || self.height < 2
            || !self.width.is_multiple_of(2)
            || !self.height.is_multiple_of(2)
        {
            return false;
        }
        let (y, uv) = Self::expected_sizes(self.width, self.height);
        self.y.len() == y && self.u.len() == uv && self.v.len() == uv
    }
}

#[derive(Debug, Clone)]
pub struct EncodedFrame {
    pub frame_id: u64,
    /// 采集帧时间，用于端到端延时估算。
    pub capture_us: u64,
    pub is_idr: bool,
    pub width: u32,
    pub height: u32,
    /// Annex-B H.264 字节流。
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
pub struct ScreenInfo {
    pub source_width: u32,
    pub source_height: u32,
    pub target_width: u32,
    pub target_height: u32,
    pub scale_factor: f32,
}

/// 进程级单调时钟原点，保证采集线程、网络任务、控制消息使用同一时间轴。
pub fn monotonic_us() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u64
}

pub fn now_duration() -> Duration {
    Duration::from_micros(monotonic_us())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_is_capped_and_even() {
        assert_eq!(target_dimensions(3840, 2160), (1920, 1080));
        assert_eq!(target_dimensions(3024, 1964), (1848, 1200));
        assert_eq!(target_dimensions(1280, 720), (1280, 720));
        assert_eq!(target_dimensions(1080, 1920), (1080, 1920));
        assert_eq!(target_dimensions(1919, 1081), (1918, 1080));
        let (w, h) = target_dimensions(2561, 1439);
        assert!(w % 2 == 0 && h % 2 == 0);
        assert!(w.max(h) <= 1920 && w.min(h) <= 1200);
    }
}
