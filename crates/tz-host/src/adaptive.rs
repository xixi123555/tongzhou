//! 发送端带宽估计与码率/帧率决策。
//!
//! 带宽估计器把结果写进共享原子变量，媒体线程只读它，不在采集循环里等待网络任务。

use rtc::interceptor::{BandwidthEstimator, EstimatorStats, Gcc, PacketReport};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

pub(crate) const MIN_BITRATE_BPS: u32 = 150_000;
pub(crate) const MAX_BITRATE_BPS: u32 = 50_000_000;

pub(crate) type NetworkEstimate = Arc<AtomicU64>;

/// 把 Gcc 包装成可共享读数：拦截器只写这里，媒体线程按帧读取。
pub(crate) struct SharedGcc {
    inner: Gcc,
    estimate: NetworkEstimate,
}

impl SharedGcc {
    pub(crate) fn new(initial_bps: u32, estimate: NetworkEstimate) -> Self {
        Self {
            inner: Gcc::new(
                f64::from(initial_bps.clamp(MIN_BITRATE_BPS, MAX_BITRATE_BPS)),
                f64::from(MIN_BITRATE_BPS),
                f64::from(MAX_BITRATE_BPS),
            ),
            estimate,
        }
    }

    fn publish(&self) {
        let bits = self.inner.target_bitrate().clamp(0.0, f64::from(u32::MAX)) as u64;
        self.estimate.store(bits, Ordering::Relaxed);
    }
}

impl BandwidthEstimator for SharedGcc {
    fn on_reports(&mut self, now: Instant, reports: &[PacketReport]) {
        self.inner.on_reports(now, reports);
        self.publish();
    }

    fn target_bitrate(&self) -> f64 {
        self.inner.target_bitrate()
    }

    fn handle_timeout(&mut self, now: Instant) {
        self.inner.handle_timeout(now);
        self.publish();
    }

    fn poll_timeout(&self) -> Option<Instant> {
        self.inner.poll_timeout()
    }

    fn stats(&self) -> EstimatorStats {
        self.inner.stats()
    }
}

/// 编码器码率不能超过当前档位上限，也不能超过估计值；估计偏低时保留最低可用码率。
pub(crate) fn effective_bitrate(max_bitrate_bps: u32, estimate_bps: u64) -> u32 {
    let estimate = estimate_bps.min(u64::from(u32::MAX)) as u32;
    let floor = max_bitrate_bps.min(MIN_BITRATE_BPS);
    max_bitrate_bps.min(estimate.max(floor))
}

/// 带宽很低时先降目标帧率，避免每一帧被迫压得很糊；正常带宽保持档位原帧率。
pub(crate) fn effective_fps(preset_fps: u32, effective_bitrate_bps: u32) -> u32 {
    let ceiling = if effective_bitrate_bps >= 1_500_000 {
        preset_fps
    } else if effective_bitrate_bps >= 600_000 {
        preset_fps.min(30)
    } else if effective_bitrate_bps >= 300_000 {
        preset_fps.min(20)
    } else {
        preset_fps.min(15)
    };
    ceiling.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitrate_never_exceeds_quality_cap_or_network_estimate() {
        assert_eq!(effective_bitrate(8_000_000, 5_000_000), 5_000_000);
        assert_eq!(effective_bitrate(8_000_000, 20_000_000), 8_000_000);
        assert_eq!(effective_bitrate(300_000, 1_000_000), 300_000);
        assert_eq!(effective_bitrate(8_000_000, 50_000), MIN_BITRATE_BPS);
    }

    #[test]
    fn low_bandwidth_lowers_fps_before_it_lowers_quality_further() {
        assert_eq!(effective_fps(60, 4_000_000), 60);
        assert_eq!(effective_fps(60, 1_000_000), 30);
        assert_eq!(effective_fps(60, 400_000), 20);
        assert_eq!(effective_fps(60, 160_000), 15);
        assert_eq!(effective_fps(30, 400_000), 20);
    }

    #[test]
    fn shared_gcc_publishes_initial_estimate() {
        let estimate = Arc::new(AtomicU64::new(4_000_000));
        let gcc = SharedGcc::new(4_000_000, Arc::clone(&estimate));
        assert_eq!(gcc.target_bitrate() as u64, 4_000_000);
        gcc.publish();
        assert_eq!(estimate.load(Ordering::Relaxed), 4_000_000);
    }
}
