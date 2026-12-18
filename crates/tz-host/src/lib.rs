//! 被控端：信令客户端、WebRTC 会话、采集编码媒体管线、输入注入与可观测性接入。

mod adaptive;
pub mod config;
mod media;
mod service;
mod session;
mod signaling;

pub use config::{load_or_create, save as save_config, HostConfig};
pub use service::{HostEvent, HostOptions, HostService, HostSnapshot};
pub use signaling::{normalize_signal_url, probe_signal};

/// 服务名，用于日志、指标与 trace 资源属性。
pub const SERVICE_NAME: &str = "host";
pub mod local_actions;
pub mod privacy;
