//! remoteFuture 桌面端：内嵌被控端服务（托盘常驻），前端复用 apps/client 的控制端界面。

mod commands;
mod permissions;
mod state;

use state::{create_state, AppState};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Manager, WindowEvent};

pub fn run() {
    // 保持 telemetry guard 存活到进程退出；初始化失败时仍允许应用启动。
    let telemetry = tz_telemetry::init_telemetry("desktop").ok();

    tauri::Builder::default()
        .on_window_event(|window, event| {
            // 关闭主窗口只隐藏，被控端服务继续在托盘常驻；退出请用托盘菜单。
            if window.label() == "main" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    let _ = window.hide();
                    api.prevent_close();
                }
            }
        })
        .setup(|app| {
            let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
            let app_state = create_state(runtime)?;
            app.manage(app_state);
            setup_tray(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_host_snapshot,
            commands::set_allow_incoming,
            commands::set_signal_url,
            commands::disconnect_active,
            commands::set_reconnect_without_verification,
            commands::probe_signal,
            commands::permission_status,
            commands::request_permission,
            commands::open_permission_settings,
        ])
        .run(tauri::generate_context!())
        .expect("运行 remoteFuture 失败");
    drop(telemetry);
}

fn setup_tray(app: &mut tauri::App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
    let emergency = MenuItem::with_id(app, "emergency", "紧急停止远程协助", true, None::<&str>)?;
    let resume = MenuItem::with_id(app, "resume", "恢复远程协助", true, None::<&str>)?;
    let disconnect = MenuItem::with_id(app, "disconnect", "断开当前会话", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 remoteFuture", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &emergency, &resume, &disconnect, &quit])?;
    let mut builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .tooltip("remoteFuture")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            "emergency" => {
                if let Some(state) = app.try_state::<AppState>() {
                    state.host.emergency_stop();
                }
            }
            "resume" => {
                if let Some(state) = app.try_state::<AppState>() {
                    state.host.reset_emergency_stop();
                }
            }
            "disconnect" => {
                if let Some(state) = app.try_state::<AppState>() {
                    state.host.disconnect_active();
                }
            }
            "quit" => {
                if let Some(state) = app.try_state::<AppState>() {
                    state.host.stop();
                }
                app.exit(0);
            }
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    /// 部分网络链路会直接重置不带后量子密钥共享的 TLS 握手。旧版 WebView2（Chromium 123）
    /// 默认不发送该密钥共享，必须显式开启 PostQuantumKyber，否则控制端连不上 wss 信令；
    /// 同时保留 wry 默认关闭的 IE 右键菜单与 SmartScreen 特性。
    #[test]
    fn main_window_enables_post_quantum_key_agreement_for_webview2() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("tauri.conf.json 必须是合法 JSON");
        let args = config["app"]["windows"][0]["additionalBrowserArgs"]
            .as_str()
            .expect("主窗口必须配置 additionalBrowserArgs");
        assert!(args.contains("--enable-features=PostQuantumKyber"));
        assert!(args.contains("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"));
    }
}
