#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod csv_import;
mod db;
mod import;
mod insights;
mod lastfm;
mod lastfm_sync;
mod listenbrainz;
mod model;
mod player;
mod service;
mod spotify;
mod spotify_sync;
mod stats;
mod sync;
mod synced;
mod tracker;
mod updater;

use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::MacosLauncher;

const HIDDEN_FLAG: &str = "--hidden";
const MINI: &str = "mini";

/// A small window that stays on top. Async, or creating it deadlocks on Windows.
#[tauri::command]
async fn open_mini(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(MINI) {
        return window.set_focus().map_err(|e| e.to_string());
    }
    WebviewWindowBuilder::new(&app, MINI, WebviewUrl::App("mini.html".into()))
        .title("Runout")
        .inner_size(360.0, 156.0)
        .resizable(false)
        .maximizable(false)
        .always_on_top(true)
        // No title bar: the page drags the window and closes it.
        .decorations(false)
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Windows only shows notifications from apps it knows by name; the portable
/// copy has no installer to register it.
#[cfg(windows)]
fn name_for_notifications(identifier: &str) {
    use std::os::windows::process::CommandExt;
    const NO_CONSOLE: u32 = 0x0800_0000;
    let key = format!(r"HKCU\Software\Classes\AppUserModelId\{identifier}");
    let added = std::process::Command::new("reg")
        .args(["add", &key, "/v", "DisplayName", "/d", "Runout", "/f"])
        .creation_flags(NO_CONSOLE)
        .output();
    if let Err(e) = added {
        eprintln!("notifications may not show: {e}");
    }
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Runout", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut tray = TrayIconBuilder::new()
        .tooltip("Runout is counting your Spotify listening")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, .. } = event {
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
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_window(app)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec![HIDDEN_FLAG])))
        .setup(|app| {
            updater::clean_up();
            #[cfg(windows)]
            name_for_notifications(&app.config().identifier);
            service::start(app.handle())?;
            // The page draws its own title bar. macOS keeps the native one.
            #[cfg(not(target_os = "macos"))]
            if let Some(window) = app.get_webview_window("main") {
                window.set_decorations(false)?;
            }
            if let Err(e) = build_tray(app) {
                eprintln!("no tray icon: {e}");
            }
            if !std::env::args().any(|a| a == HIDDEN_FLAG) {
                show_window(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // The main window hides to the tray; the mini player really closes.
            if let (WindowEvent::CloseRequested { api, .. }, "main") = (event, window.label()) {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            service::get_now,
            service::get_dashboard,
            service::get_strip,
            service::get_ledger,
            service::import_paths,
            service::connect_listenbrainz,
            service::disconnect_listenbrainz,
            service::connect_lastfm,
            service::disconnect_lastfm,
            open_mini,
            service::control_player,
            spotify::spotify_linked,
            spotify::connect_spotify,
            spotify::disconnect_spotify,
            spotify::search_spotify,
            spotify::play_uri,
            spotify::play_song,
            spotify_sync::spotify_sync_status,
            spotify_sync::set_spotify_sync,
            insights::get_insights,
            insights::get_comparison,
            updater::check_update,
            updater::install_update
        ])
        .run(tauri::generate_context!())
        .expect("Runout could not start");
}
