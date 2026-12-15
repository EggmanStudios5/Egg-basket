mod clipboard;
mod commands;
mod db;
mod ocr;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

use crate::clipboard::{spawn_watcher, ClipboardController};
use crate::commands::{hide_main_window, AppState};
use crate::db::Database;

const TRAY_TOGGLE_DEBOUNCE: Duration = Duration::from_millis(200);

fn toggle_overlay(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    if window.is_visible().unwrap_or(false) {
        let state = app.state::<AppState>();
        hide_main_window(app, &state);
        return;
    }

    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(guard) = state.last_hidden_at.lock() {
            if let Some(hidden_at) = *guard {
                if hidden_at.elapsed() < TRAY_TOGGLE_DEBOUNCE {
                    return;
                }
            }
        }
    }

    let _ = window.center();
    let _ = window.show();
    let _ = window.set_focus();
    let _ = app.emit("overlay-opened", ());
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let data_dir = app.path().app_data_dir()?;
            let db_path = data_dir.join("eggmanclip.db");
            let db = Arc::new(Database::open(&db_path)?);
            let clipboard = Arc::new(ClipboardController::new());

            let state = AppState {
                db: Arc::clone(&db),
                clipboard: Arc::clone(&clipboard),
                last_hidden_at: Mutex::new(None),
            };
            app.manage(state);

            spawn_watcher(app.handle().clone(), Arc::clone(&db), Arc::clone(&clipboard));

            let toggle_item =
                MenuItemBuilder::with_id("toggle", "Toggle EggmanClip").build(app)?;
            let purge_item =
                MenuItemBuilder::with_id("purge_sensitive", "Purge Sensitive Items").build(app)?;
            let clear_item =
                MenuItemBuilder::with_id("clear_history", "Clear History").build(app)?;
            let separator = PredefinedMenuItem::separator(app)?;
            let quit_item = MenuItemBuilder::with_id("quit", "Quit").build(app)?;

            let tray_menu = MenuBuilder::new(app)
                .items(&[&toggle_item, &purge_item, &clear_item, &separator, &quit_item])
                .build()?;

            let icon = app
                .default_window_icon()
                .ok_or("Missing default window icon")?
                .clone();

            TrayIconBuilder::with_id("eggmanclip-tray")
                .icon(icon)
                .tooltip("EggmanClip")
                .menu(&tray_menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app_handle, event| match event.id().as_ref() {
                    "toggle" => toggle_overlay(app_handle),
                    "purge_sensitive" => {
                        let state = app_handle.state::<AppState>();
                        if let Ok(hashes) = state.db.purge_sensitive_now() {
                            if !hashes.is_empty() {
                                state.clipboard.clear_if_matching_hashes(&hashes);
                                let _ = app_handle.emit("clipboard-updated", ());
                            }
                        }
                    }
                    "clear_history" => {
                        let state = app_handle.state::<AppState>();
                        if state.db.clear_all().is_ok() {
                            let _ = app_handle.emit("clipboard-updated", ());
                        }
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

            #[cfg(target_os = "macos")]
            let primary_shortcut =
                Shortcut::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::KeyV);
            #[cfg(not(target_os = "macos"))]
            let primary_shortcut =
                Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyV);

            app.handle().plugin(
                tauri_plugin_global_shortcut::Builder::new()
                    .with_handler(move |app_handle, shortcut, event| {
                        if shortcut == &primary_shortcut && event.state() == ShortcutState::Pressed
                        {
                            toggle_overlay(app_handle);
                        }
                    })
                    .build(),
            )?;

            app.global_shortcut().register(primary_shortcut)?;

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
                        hide_main_window(&app_handle, &state);
                    }
                    _ => {}
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_items,
            commands::paste_item,
            commands::ocr_item,
            commands::delete_item,
            commands::clear_history,
            commands::purge_sensitive,
            commands::get_settings,
            commands::set_auto_purge_sensitive,
            commands::check_ocr_available,
            commands::hide_overlay,
        ])
        .run(tauri::generate_context!())
        .expect("error while running EggmanClip");
}
