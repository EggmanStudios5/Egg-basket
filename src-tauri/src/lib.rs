mod clipboard;
mod commands;
mod db;
mod ocr;
mod secrets;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;

use crate::clipboard::{spawn_watcher, ClipboardController};
use crate::commands::{
    hide_main_window, open_overlay, register_global_hotkey, should_hide_on_blur, sync_pause_state,
    toggle_overlay, AppState,
};
use crate::db::{default_hotkey, Database};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let data_dir = app.path().app_data_dir()?;
            let db_path = data_dir.join("egg_basket.db");
            let db = Arc::new(Database::open(&db_path)?);
            let clipboard = Arc::new(ClipboardController::new());
            let initial_settings = db.get_settings()?;

            let open_item = MenuItemBuilder::with_id("open", "Open").build(app)?;
            let pause_item = MenuItemBuilder::with_id("pause_capture", "Pause Capture").build(app)?;
            let settings_item = MenuItemBuilder::with_id("settings", "Settings").build(app)?;
            let separator = PredefinedMenuItem::separator(app)?;
            let quit_item = MenuItemBuilder::with_id("quit", "Quit").build(app)?;

            let tray_menu = MenuBuilder::new(app)
                .items(&[
                    &open_item,
                    &pause_item,
                    &settings_item,
                    &separator,
                    &quit_item,
                ])
                .build()?;

            let state = AppState {
                db: Arc::clone(&db),
                clipboard: Arc::clone(&clipboard),
                last_hidden_at: Mutex::new(None),
                last_shown_at: Mutex::new(None),
                active_hotkey: Mutex::new(initial_settings.hotkey.clone()),
                suppress_blur_hide: AtomicBool::new(false),
                pause_menu_item: Mutex::new(Some(pause_item)),
            };
            app.manage(state);

            spawn_watcher(app.handle().clone(), Arc::clone(&db), Arc::clone(&clipboard));

            let icon = app
                .default_window_icon()
                .ok_or("Missing default window icon")?
                .clone();

            TrayIconBuilder::with_id("egg-basket-tray")
                .icon(icon)
                .tooltip("Egg Basket")
                .menu(&tray_menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app_handle, event| match event.id().as_ref() {
                    "open" => open_overlay(app_handle),
                    "pause_capture" => {
                        let state = app_handle.state::<AppState>();
                        let next_paused = !state.clipboard.is_paused();
                        sync_pause_state(app_handle, &state, next_paused);
                    }
                    "settings" => {
                        open_overlay(app_handle);
                        let _ = app_handle.emit("open-settings", ());
                    }
                    "quit" => app_handle.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_overlay(tray.app_handle());
                    }
                })
                .build(app)?;

            if register_global_hotkey(app.handle(), &initial_settings.hotkey).is_err() {
                let fallback = default_hotkey();
                let _ = register_global_hotkey(app.handle(), fallback);
                let state = app.state::<AppState>();
                if let Ok(mut guard) = state.active_hotkey.lock() {
                    *guard = fallback.to_string();
                };
            }

            if let Some(main_window) = app.get_webview_window("main") {
                let app_handle = app.handle().clone();
                main_window.on_window_event(move |event| match event {
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let state = app_handle.state::<AppState>();
                        hide_main_window(&app_handle, &state);
                    }
                    WindowEvent::Focused(false) => {
                        let state = app_handle.state::<AppState>();
                        if should_hide_on_blur(&state) {
                            hide_main_window(&app_handle, &state);
                        }
                    }
                    _ => {}
                });
            }

            let start_hidden = std::env::args()
                .any(|arg| arg == "--autostart" || arg == "--minimized");
            if !start_hidden {
                open_overlay(app.handle());
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_items,
            commands::paste_item,
            commands::toggle_pin_item,
            commands::ocr_item,
            commands::delete_item,
            commands::clear_history,
            commands::purge_sensitive,
            commands::get_settings,
            commands::update_settings,
            commands::set_capture_paused,
            commands::export_backup,
            commands::import_backup,
            commands::check_ocr_available,
            commands::hide_overlay,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Egg Basket");
}
