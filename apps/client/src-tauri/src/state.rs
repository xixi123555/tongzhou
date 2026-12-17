//! 桌面端进程内状态：被控端服务、配置持久化与 Tokio 运行时。

use anyhow::Result;
use std::path::PathBuf;
use std::sync::Mutex;
use tokio::runtime::Runtime;
use tz_host::{HostConfig, HostOptions, HostService};

pub struct AppState {
    pub host: HostService,
    pub config: Mutex<HostConfig>,
    pub config_path: PathBuf,
    /// 保持后台信令/媒体任务所在的运行时存活。
    pub _runtime: Runtime,
}

impl AppState {
    /// 原子地修改并保存配置；写盘成功后才替换内存配置。
    pub fn update_config<F>(&self, mutate: F) -> Result<(), String>
    where
        F: FnOnce(&mut HostConfig),
    {
        let mut guard = self.config.lock().map_err(|_| "配置状态已损坏".to_string())?;
        let mut next = guard.clone();
        mutate(&mut next);
        tz_host::save_config(&next, &self.config_path).map_err(|error| format!("保存设置失败：{error}"))?;
        *guard = next;
        Ok(())
    }
}

/// 从本地配置生成被控端启动参数。
pub fn host_options(config: &HostConfig) -> HostOptions {
    HostOptions {
        device_id: config.device_id.clone(),
        host_name: config.host_name.clone(),
        signal_url: config.signal_url.clone(),
        access_code: config.access_code.clone(),
        allow_incoming: config.allow_incoming,
        trusted_controller_token_hashes: config.trusted_controller_token_hashes.clone(),
        quality: config.quality_preset(),
        force_software: config.force_software,
        synthetic: std::env::var("TZ_SYNTHETIC").ok().as_deref() == Some("1"),
    }
}

/// 桌面端启动时构建 AppState（测试与 run 共用）。
pub fn create_state(runtime: Runtime) -> Result<AppState> {
    let (config, config_path) = tz_host::load_or_create()?;
    let options = host_options(&config);
    let host = HostService::start(options, runtime.handle())?;
    Ok(AppState { host, config: Mutex::new(config), config_path, _runtime: runtime })
}
