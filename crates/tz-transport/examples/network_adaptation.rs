//! 弱网切换建议基准（P8-3）：解析 bench/network/profiles.yaml 并核对各配置的建议模式。
//! 用法：`cargo run --release -p tz-transport --example network_adaptation`

use tz_transport::adaptation::{recommend_mode, AdaptationConfig, NetworkStats};

fn parse_profiles(yaml: &str) -> Vec<(String, NetworkStats)> {
    let mut profiles: Vec<(String, NetworkStats)> = Vec::new();
    let mut current: Option<(String, NetworkStats)> = None;
    for line in yaml.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "profiles:" {
            continue;
        }
        if !line.starts_with("    ") && trimmed.ends_with(':') {
            if let Some(done) = current.take() {
                profiles.push(done);
            }
            current = Some((
                trimmed.trim_end_matches(':').to_owned(),
                NetworkStats { bandwidth_kbps: 0.0, packet_loss: 0.0, rtt_ms: 0.0, jitter_ms: 0.0 },
            ));
            continue;
        }
        let Some((_, stats)) = current.as_mut() else { continue };
        let Some((key, value)) = trimmed.split_once(':') else { continue };
        let Ok(number) = value.trim().parse::<f64>() else { continue };
        match key.trim() {
            "bandwidth_kbps" => stats.bandwidth_kbps = number,
            "packet_loss" => stats.packet_loss = number,
            "rtt_ms" => stats.rtt_ms = number,
            "jitter_ms" => stats.jitter_ms = number,
            _ => {}
        }
    }
    if let Some(done) = current.take() {
        profiles.push(done);
    }
    profiles
}

fn main() {
    let profiles = parse_profiles(include_str!("../../../bench/network/profiles.yaml"));
    let config = AdaptationConfig::default();
    let mut checked = 0usize;
    let mut passed = 0usize;
    for (name, stats) in &profiles {
        let suggestion = recommend_mode(stats, &config);
        let expected = name == "EXTREME";
        let got_semantic = suggestion
            .as_ref()
            .is_some_and(|item| item.mode == tz_transport::adaptation::TransportMode::Semantic);
        let correct = if expected {
            got_semantic && suggestion.as_ref().is_some_and(|item| item.requires_confirmation)
        } else {
            suggestion.is_none()
        };
        checked += 1;
        if correct {
            passed += 1;
        }
        eprintln!("配置 {name}: 建议={:?} 正确={correct}", suggestion.as_ref().map(|item| item.mode));
    }
    let ratio = passed as f64 / checked.max(1) as f64;
    let pass = checked >= 5 && passed == checked;
    println!(
        "{{\"metric_id\":\"P8-3-profiles\",\"name\":\"弱网配置切换建议核对\",\"unit\":\"ratio\",\"target\":\"1.0\",\"value\":{ratio:.4},\"samples\":{checked},\"pass\":{pass}}}"
    );
    if !pass {
        std::process::exit(1);
    }
}
