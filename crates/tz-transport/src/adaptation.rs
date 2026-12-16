//! 弱网自动切换建议（P8-3）：根据当前带宽与丢包率建议切换 HYBRID/SEMANTIC，
//! 需要用户一次点击确认；真正切换与网络质量采集由控制端/传输层接入。
//!
//! 默认阈值：带宽低于 500 kbps 或丢包高于 10% 建议切换；带宽低于 250 kbps
//! 或丢包高于 20% 时更激进地建议 SEMANTIC，否则建议 HYBRID。

use serde::{Deserialize, Serialize};

/// 传输模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportMode {
    Video,
    Hybrid,
    Semantic,
}

/// 网络质量采样。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NetworkStats {
    pub bandwidth_kbps: f64,
    /// 0~1 比例。
    pub packet_loss: f64,
    pub rtt_ms: f64,
    #[serde(default)]
    pub jitter_ms: f64,
}

/// 切换阈值配置。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdaptationConfig {
    pub weak_bandwidth_kbps: f64,
    pub loss_threshold: f64,
    pub semantic_bandwidth_kbps: f64,
    pub semantic_loss_threshold: f64,
}

impl Default for AdaptationConfig {
    fn default() -> Self {
        Self {
            weak_bandwidth_kbps: 500.0,
            loss_threshold: 0.10,
            semantic_bandwidth_kbps: 250.0,
            semantic_loss_threshold: 0.20,
        }
    }
}

/// 自动切换建议；`requires_confirmation` 始终为真（方案要求用户 1 次点击确认）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchSuggestion {
    pub mode: TransportMode,
    pub reason: String,
    pub requires_confirmation: bool,
}

/// 根据网络质量建议是否切换传输模式；无需切换时返回 None。
pub fn recommend_mode(stats: &NetworkStats, config: &AdaptationConfig) -> Option<SwitchSuggestion> {
    let low_bandwidth = stats.bandwidth_kbps < config.weak_bandwidth_kbps;
    let high_loss = stats.packet_loss > config.loss_threshold;
    if !low_bandwidth && !high_loss {
        return None;
    }
    let severe = stats.bandwidth_kbps < config.semantic_bandwidth_kbps
        || stats.packet_loss > config.semantic_loss_threshold;
    let mode = if severe { TransportMode::Semantic } else { TransportMode::Hybrid };
    let mut reasons = Vec::new();
    if low_bandwidth {
        reasons.push(format!(
            "带宽 {:.0} kbps 低于 {:.0} kbps 阈值",
            stats.bandwidth_kbps, config.weak_bandwidth_kbps
        ));
    }
    if high_loss {
        reasons.push(format!(
            "丢包率 {:.1}% 高于 {:.1}% 阈值",
            stats.packet_loss * 100.0,
            config.loss_threshold * 100.0
        ));
    }
    reasons.push(match mode {
        TransportMode::Semantic => "建议切换 SEMANTIC 模式".into(),
        TransportMode::Hybrid => "建议切换 HYBRID 模式".into(),
        TransportMode::Video => "保持视频模式".into(),
    });
    Some(SwitchSuggestion { mode, reason: reasons.join("；"), requires_confirmation: true })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(bandwidth_kbps: f64, packet_loss: f64) -> NetworkStats {
        NetworkStats { bandwidth_kbps, packet_loss, rtt_ms: 50.0, jitter_ms: 0.0 }
    }

    #[test]
    fn good_network_does_not_suggest_switch() {
        let config = AdaptationConfig::default();
        assert!(recommend_mode(&stats(100_000.0, 0.0), &config).is_none());
        assert!(recommend_mode(&stats(20_000.0, 0.005), &config).is_none());
        assert!(recommend_mode(&stats(2_000.0, 0.03), &config).is_none());
        // 恰好等于阈值时不触发（要求“低于”与“高于”）。
        assert!(recommend_mode(&stats(500.0, 0.10), &config).is_none());
    }

    #[test]
    fn weak_network_suggests_hybrid() {
        let suggestion =
            recommend_mode(&stats(400.0, 0.02), &AdaptationConfig::default()).expect("应建议切换");
        assert_eq!(suggestion.mode, TransportMode::Hybrid);
        assert!(suggestion.requires_confirmation);
        assert!(suggestion.reason.contains("带宽"));
        let suggestion =
            recommend_mode(&stats(1_000.0, 0.11), &AdaptationConfig::default()).expect("应建议切换");
        assert_eq!(suggestion.mode, TransportMode::Hybrid);
    }

    #[test]
    fn severe_network_suggests_semantic() {
        let suggestion =
            recommend_mode(&stats(200.0, 0.10), &AdaptationConfig::default()).expect("应建议切换");
        assert_eq!(suggestion.mode, TransportMode::Semantic);
        assert!(suggestion.reason.contains("SEMANTIC"));
        let suggestion =
            recommend_mode(&stats(1_000.0, 0.25), &AdaptationConfig::default()).expect("应建议切换");
        assert_eq!(suggestion.mode, TransportMode::Semantic);
    }
}
