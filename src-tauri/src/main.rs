#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod daemon;
mod store;

use std::sync::Mutex;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use v2t_core::ipc::State as TunnelState;

use commands::AppStore;

fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Tray "Connect/Disconnect": toggles using the last selected profile.
async fn toggle(app: AppHandle) {
    let connected = matches!(
        commands::status().await.map(|s| s.state),
        Ok(TunnelState::Connected | TunnelState::Connecting | TunnelState::Blocked)
    );
    let result = if connected {
        commands::disconnect().await.map(|_| ())
    } else {
        let last = app
            .state::<AppStore>()
            .lock()
            .unwrap()
            .settings
            .last_profile
            .clone();
        match last {
            Some(id) => commands::connect_profile(&app.state::<AppStore>(), &id)
                .await
                .map(|_| ()),
            None => {
                show_window(&app);
                Err("Pick a location first".into())
            }
        }
    };
    let _ = app.emit("tunnel-changed", result.err());
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show V2Tunnel", true, None::<&str>)?;
    let toggle_item = MenuItem::with_id(app, "toggle", "Connect / Disconnect", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &toggle_item,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("V2Tunnel")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_window(app),
            "toggle" => {
                tauri::async_runtime::spawn(toggle(app.clone()));
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

fn main() {
    let start_minimized = std::env::args().any(|a| a == "--minimized");

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage::<AppStore>(Mutex::new(store::Store::open()))
        .setup(move |app| {
            build_tray(app.handle())?;
            if start_minimized {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }

            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let (auto, last) = {
                    let store = handle.state::<AppStore>();
                    let s = store.lock().unwrap();
                    (s.settings.auto_connect, s.settings.last_profile.clone())
                };
                let idle = matches!(
                    commands::status().await.map(|s| s.state),
                    Ok(TunnelState::Disconnected)
                );
                if let (true, true, Some(id)) = (auto, idle, last) {
                    let result = commands::connect_profile(&handle.state::<AppStore>(), &id).await;
                    let _ = handle.emit("tunnel-changed", result.err());
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps the app (and tunnel) running in the tray.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::import_links,
            commands::import_subscription,
            commands::delete_profiles,
            commands::save_settings,
            commands::connect,
            commands::disconnect,
            commands::status,
            commands::logs,
            commands::ping_all,
            commands::real_delay,
            commands::speed_test,
            commands::traffic,
            commands::reset_traffic,
            commands::public_ip,
        ])
        .run(tauri::generate_context!())
        .expect("error while running V2Tunnel");
}
