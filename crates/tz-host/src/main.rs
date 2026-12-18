//! tz-host 可执行程序：无界面被控端，供端到端测试、服务器与后台运行使用。
//!
//! 示例：`TZ_CONFIG_DIR=/tmp/tz-host tz-host --signal ws://127.0.0.1:7002/ws --synthetic --code abc234`

use anyhow::{bail, Context, Result};
use tz_host::{HostOptions, HostService};
use tz_types::tz::transport::v1::QualityPreset;

/// 独立 Windows 控制台被控端的主线程栈只有 1 MiB。`#[tokio::main]` 生成的入口
/// future 在部分工具链上会超过它，因此在普通线程上用显式大栈运行同一入口。
fn main() {
    let child = std::thread::Builder::new()
        .name("tz-host-main".into())
        .stack_size(32 * 1024 * 1024)
        .spawn(run_main)
        .expect("启动 tz-host 主线程失败");
    if let Err(panic) = child.join() {
        std::panic::resume_unwind(panic);
    }
}

#[tokio::main]
async fn run_main() -> Result<()> {
    let crash_dir = std::env::var_os("TZ_CRASH_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("remotefuture-crash"));
    tz_release::install_panic_hook(crash_dir);
    let guard = match tz_telemetry::init_telemetry(tz_host::SERVICE_NAME) {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!("telemetry 初始化失败: {error}");
            None
        }
    };

    let (mut config, config_path) = tz_host::load_or_create()?;
    let mut signal_url = config.signal_url.clone();
    let mut code_override: Option<String> = None;
    let mut synthetic = std::env::var("TZ_SYNTHETIC").ok().as_deref() == Some("1");
    let mut allow_incoming = config.allow_incoming;
    let mut name_override: Option<String> = None;
    let mut quality = config.quality_preset();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--signal" => signal_url = args.next().context("--signal 缺少参数")?,
            "--device-id" => config.device_id = args.next().context("--device-id 缺少参数")?,
            "--code" => code_override = Some(args.next().context("--code 缺少参数")?),
            "--name" => name_override = Some(args.next().context("--name 缺少参数")?),
            "--quality" => {
                let value = args.next().context("--quality 缺少参数")?;
                quality = match value.as_str() {
                    "auto" => QualityPreset::Auto,
                    "smooth" => QualityPreset::Smooth,
                    "hd" => QualityPreset::Hd,
                    "original" => QualityPreset::Original,
                    other => bail!("未知画质: {other}"),
                };
            }
            "--synthetic" => synthetic = true,
            "--no-incoming" => allow_incoming = false,
            "--force-software" => config.force_software = true,
            "--help" | "-h" => {
                println!(
                    "tz-host [--signal URL] [--device-id ID] [--code CODE] [--name NAME] \
                     [--quality auto|smooth|hd|original] [--synthetic] [--no-incoming] [--force-software]\n\
                     配置目录可用 TZ_CONFIG_DIR 环境变量隔离。"
                );
                return Ok(());
            }
            other => bail!("未知参数: {other}"),
        }
    }

    let access_code = code_override.unwrap_or_else(|| config.access_code.clone());
    let options = HostOptions {
        device_id: config.device_id.clone(),
        host_name: name_override.unwrap_or_else(|| config.host_name.clone()),
        signal_url: signal_url.clone(),
        access_code,
        allow_incoming,
        trusted_controller_token_hashes: config.trusted_controller_token_hashes.clone(),
        quality,
        force_software: config.force_software,
        synthetic,
    };
    let service = HostService::start(options, &tokio::runtime::Handle::current())?;
    let snapshot = service.snapshot();
    println!("DEVICE_ID={}", snapshot.device_id);
    println!("CODE={}", snapshot.access_code);
    println!("SIGNAL_URL={}", snapshot.signal_url);
    println!("HOST_NAME={}", snapshot.host_name);
    println!("CONFIG_PATH={}", config_path.display());

    let mut events = service.events();
    let event_task = tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => tracing::info!(?event, "被控端事件"),
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    });

    tokio::signal::ctrl_c().await.context("等待 Ctrl+C 失败")?;
    service.stop();
    event_task.abort();
    if let Some(guard) = guard {
        if let Err(error) = guard.shutdown() {
            eprintln!("telemetry 关闭失败: {error}");
        }
    }
    Ok(())
}
