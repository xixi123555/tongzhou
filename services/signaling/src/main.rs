//! tz-signaling 可执行程序：本地开发默认监听 0.0.0.0:7002。
//!
//! 环境变量：
//! - `TZ_SIGNALING_ADDR`：监听地址（默认 0.0.0.0:7002）
//! - `TZ_ICE_SERVERS`：JSON 数组 `[{"urls":["stun:..."],"username":"","credential":""}]`
//! - `TZ_TURN_URL` / `TZ_TURN_SECRET` / `TZ_TURN_TTL_SECS`：启用 coturn REST 限时凭证

use anyhow::Context;
use std::net::SocketAddr;
use tz_types::tz::transport::v1::IceServer;

#[derive(serde::Deserialize)]
struct IceServerEntry {
    urls: Vec<String>,
    #[serde(default)]
    username: String,
    #[serde(default)]
    credential: String,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let guard = match tz_telemetry::init_telemetry(tz_signaling::SERVICE_NAME) {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!("telemetry 初始化失败: {error}");
            None
        }
    };
    let listen: SocketAddr = std::env::var("TZ_SIGNALING_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:7002".to_owned())
        .parse()
        .context("TZ_SIGNALING_ADDR 不是合法监听地址")?;

    let ice_servers = match std::env::var("TZ_ICE_SERVERS") {
        Ok(raw) if !raw.trim().is_empty() => serde_json::from_str::<Vec<IceServerEntry>>(&raw)
            .context("TZ_ICE_SERVERS 必须是 JSON 数组")?
            .into_iter()
            .map(|entry| IceServer {
                urls: entry.urls,
                username: entry.username,
                credential: entry.credential,
            })
            .collect(),
        _ => Vec::new(),
    };

    let turn = match (std::env::var("TZ_TURN_URL"), std::env::var("TZ_TURN_SECRET")) {
        (Ok(urls), Ok(secret)) if !urls.trim().is_empty() && !secret.trim().is_empty() => {
            let ttl = std::env::var("TZ_TURN_TTL_SECS")
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(24 * 60 * 60);
            let urls =
                urls.split(',').map(str::trim).filter(|url| !url.is_empty()).map(ToOwned::to_owned).collect();
            Some(tz_signaling::TurnConfig::new(urls, secret, ttl)?)
        }
        _ => None,
    };

    let config = tz_signaling::SignalingConfig { ice_servers, turn };
    let handle = tz_signaling::bind(listen, config).await.context("启动信令服务失败")?;
    tracing::info!(addr = %handle.addr, "信令服务已启动");
    println!("tz-signaling listening on ws://{}", handle.addr);
    tokio::signal::ctrl_c().await.context("等待 Ctrl+C 失败")?;
    handle.shutdown();
    handle.wait().await;
    if let Some(guard) = guard {
        if let Err(error) = guard.shutdown() {
            eprintln!("telemetry 关闭失败: {error}");
        }
    }
    Ok(())
}
