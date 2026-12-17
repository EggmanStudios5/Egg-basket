use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use tauri::menu::MenuItem;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt as AutostartExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::clipboard::{current_unix_seconds, simulate_paste, strip_html, ClipboardController};
use crate::db::{default_hotkey, AppSettings, ClipboardItemDto, ContentKind, Database, NewClipboardEntry};
use crate::ocr;
use crate::secrets::detect_secret;

const TRAY_TOGGLE_DEBOUNCE: Duration = Duration::from_millis(200);
const FOCUS_HIDE_GRACE: Duration = Duration::from_millis(350);

pub struct AppState {
    pub db: Arc<Database>,
    pub clipboard: Arc<ClipboardController>,
    pub last_hidden_at: Mutex<Option<Instant>>,
    pub last_shown_at: Mutex<Option<Instant>>,
    pub active_hotkey: Mutex<String>,
    pub suppress_blur_hide: AtomicBool,
    pub pause_menu_item: Mutex<Option<MenuItem<tauri::Wry>>>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateSettingsInput {
    pub hotkey: String,
    pub max_history_items: u32,
    pub ocr_enabled: bool,
    pub auto_purge_sensitive: bool,
    pub secret_purge_minutes: u32,
    pub launch_on_startup: bool,
    pub capture_paused: bool,
}

struct BlurHideGuard<'a>(&'a AtomicBool);

impl<'a> BlurHideGuard<'a> {
    fn new(flag: &'a AtomicBool) -> Self {
        flag.store(true, Ordering::Relaxed);
        Self(flag)
    }
}

impl Drop for BlurHideGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

pub fn open_overlay(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(guard) = state.last_hidden_at.lock() {
            if let Some(hidden_at) = *guard {
                if hidden_at.elapsed() < TRAY_TOGGLE_DEBOUNCE {
                    return;
                }
            }
        }
        if let Ok(mut guard) = state.last_shown_at.lock() {
            *guard = Some(Instant::now());
        }
    }

    let _ = window.unminimize();
    let _ = window.center();
    let _ = window.show();
    let _ = window.set_focus();
    let _ = app.emit("overlay-opened", ());
}

pub fn should_hide_on_blur(state: &AppState) -> bool {
    if state.suppress_blur_hide.load(Ordering::Relaxed) {
        return false;
    }
    if let Ok(guard) = state.last_shown_at.lock() {
        if let Some(shown_at) = *guard {
            if shown_at.elapsed() < FOCUS_HIDE_GRACE {
                return false;
            }
        }
    }
    true
}

pub fn toggle_overlay(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    if window.is_visible().unwrap_or(false) {
        let state = app.state::<AppState>();
        hide_main_window(app, &state);
        return;
    }

    open_overlay(app);
}

pub fn hide_main_window(app: &AppHandle, state: &AppState) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
        if let Ok(mut guard) = state.last_hidden_at.lock() {
            *guard = Some(Instant::now());
        }
    }
}

pub fn register_global_hotkey(app: &AppHandle, hotkey: &str) -> Result<(), String> {
    let shortcut = Shortcut::from_str(hotkey.trim())
        .map_err(|err| format!("Invalid global shortcut '{hotkey}': {err}"))?;
    app.global_shortcut()
        .on_shortcut(shortcut, |app_handle, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                toggle_overlay(app_handle);
            }
        })
        .map_err(|err| format!("Failed to register global shortcut '{hotkey}': {err}"))
}

pub fn sync_pause_state(app: &AppHandle, state: &AppState, paused: bool) {
    state.clipboard.set_paused(paused);
    if let Ok(guard) = state.pause_menu_item.lock() {
        if let Some(ref item) = *guard {
            let label = if paused {
                "Resume Capture"
            } else {
                "Pause Capture"
            };
            let _ = item.set_text(label);
        }
    }
    let _ = app.emit("capture-state-changed", paused);
}

fn enrich_settings(app: &AppHandle, state: &AppState, mut settings: AppSettings) -> AppSettings {
    settings.launch_on_startup = app.autolaunch().is_enabled().unwrap_or(false);
    settings.capture_paused = state.clipboard.is_paused();
    settings
}

#[tauri::command]
pub fn list_items(
    state: State<'_, AppState>,
    query: Option<String>,
    kind: Option<String>,
    only_sensitive: bool,
    only_pinned: bool,
) -> Result<Vec<ClipboardItemDto>, String> {
    state
        .db
        .list_items(query.as_deref(), kind.as_deref(), only_sensitive, only_pinned)
}

#[tauri::command]
pub async fn paste_item(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    raw_formatting: bool,
) -> Result<(), String> {
    let record = state
        .db
        .get_entry(id)?
        .ok_or_else(|| "Clipboard entry no longer exists.".to_string())?;

    match record.content_type {
        ContentKind::Text => {
            let text = record.plain_text.unwrap_or_default();
            state.clipboard.write_plain_text(&text)?;
        }
        ContentKind::Html => {
            let plain = match record.plain_text {
                Some(t) if !t.trim().is_empty() => strip_html(&t),
                _ => strip_html(&record.html_content.clone().unwrap_or_default()),
            };
            if raw_formatting {
                if let Some(html) = record.html_content {
                    state.clipboard.write_html(&html, &plain)?;
                } else {
                    state.clipboard.write_plain_text(&plain)?;
                }
            } else {
                state.clipboard.write_plain_text(&plain)?;
            }
        }
        ContentKind::Image => {
            let png = record
                .image_blob
                .ok_or_else(|| "Missing image payload for entry.".to_string())?;
            state.clipboard.write_png_image(&png)?;
        }
    }

    hide_main_window(&app, &state);
    tauri::async_runtime::spawn_blocking(|| {
        std::thread::sleep(Duration::from_millis(90));
        simulate_paste()
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(())
}

#[tauri::command]
pub fn toggle_pin_item(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
) -> Result<bool, String> {
    let pinned = state.db.toggle_pin(id, current_unix_seconds())?;
    let _ = app.emit("clipboard-updated", ());
    Ok(pinned)
}

#[tauri::command]
pub async fn ocr_item(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    paste_after: bool,
) -> Result<String, String> {
    let settings = state.db.get_settings()?;
    if !settings.ocr_enabled {
        return Err("Local OCR is disabled in Settings.".to_string());
    }

    let record = state
        .db
        .get_entry(id)?
        .ok_or_else(|| "Clipboard entry no longer exists.".to_string())?;

    if record.content_type != ContentKind::Image {
        return Err("OCR is only available on image entries.".to_string());
    }

    let png_bytes = record
        .image_blob
        .ok_or_else(|| "Missing image payload for OCR.".to_string())?;

    let extracted = tauri::async_runtime::spawn_blocking(move || ocr::extract_text_from_png(&png_bytes))
        .await
        .map_err(|e| e.to_string())??;

    let secret_kind = detect_secret(&extracted).map(str::to_string);
    let entry = NewClipboardEntry {
        content_hash: crate::clipboard::hash_text_entry(ContentKind::Text, &extracted, None),
        content_type: ContentKind::Text,
        plain_text: Some(extracted.clone()),
        html_content: None,
        image_blob: None,
        image_width: None,
        image_height: None,
        is_sensitive: secret_kind.is_some(),
        secret_kind,
    };

    state.db.upsert_entry(entry, current_unix_seconds())?;
    state.clipboard.write_plain_text(&extracted)?;
    let _ = app.emit("clipboard-updated", ());

    if paste_after {
        hide_main_window(&app, &state);
        tauri::async_runtime::spawn_blocking(|| {
            std::thread::sleep(Duration::from_millis(90));
            simulate_paste()
        })
        .await
        .map_err(|e| e.to_string())??;
    }

    Ok(extracted)
}

#[tauri::command]
pub fn delete_item(app: AppHandle, state: State<'_, AppState>, id: i64) -> Result<(), String> {
    if state.db.delete_entry(id)? {
        let _ = app.emit("clipboard-updated", ());
    }
    Ok(())
}

#[tauri::command]
pub fn clear_history(
    app: AppHandle,
    state: State<'_, AppState>,
    include_pinned: bool,
) -> Result<usize, String> {
    let deleted = state.db.clear_history(include_pinned)?;
    let _ = app.emit("clipboard-updated", ());
    Ok(deleted)
}

#[tauri::command]
pub fn purge_sensitive(app: AppHandle, state: State<'_, AppState>) -> Result<usize, String> {
    let hashes = state.db.purge_sensitive_now()?;
    let count = hashes.len();
    if count > 0 {
        state.clipboard.clear_if_matching_hashes(&hashes);
        let _ = app.emit("clipboard-updated", ());
    }
    Ok(count)
}

#[tauri::command]
pub fn get_settings(app: AppHandle, state: State<'_, AppState>) -> Result<AppSettings, String> {
    let persisted = state.db.get_settings()?;
    Ok(enrich_settings(&app, &state, persisted))
}

#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    input: UpdateSettingsInput,
) -> Result<AppSettings, String> {
    let trimmed_hotkey = if input.hotkey.trim().is_empty() {
        default_hotkey().to_string()
    } else {
        input.hotkey.trim().to_string()
    };

    Shortcut::from_str(&trimmed_hotkey)
        .map_err(|err| format!("Invalid global shortcut '{trimmed_hotkey}': {err}"))?;

    let previous_hotkey = state
        .active_hotkey
        .lock()
        .map_err(|e| e.to_string())?
        .clone();

    if trimmed_hotkey != previous_hotkey {
        let _ = app.global_shortcut().unregister_all();
        if let Err(err) = register_global_hotkey(&app, &trimmed_hotkey) {
            let _ = register_global_hotkey(&app, &previous_hotkey);
            return Err(err);
        }
        if let Ok(mut guard) = state.active_hotkey.lock() {
            *guard = trimmed_hotkey.clone();
        }
    }

    let current_autostart = app.autolaunch().is_enabled().unwrap_or(false);
    if input.launch_on_startup != current_autostart {
        if input.launch_on_startup {
            app.autolaunch().enable().map_err(|e| e.to_string())?;
        } else {
            app.autolaunch().disable().map_err(|e| e.to_string())?;
        }
    }

    sync_pause_state(&app, &state, input.capture_paused);

    let saved = state.db.save_settings(
        &trimmed_hotkey,
        input.max_history_items,
        input.ocr_enabled,
        input.auto_purge_sensitive,
        input.secret_purge_minutes,
        current_unix_seconds(),
    )?;

    let enriched = enrich_settings(&app, &state, saved);
    let _ = app.emit("clipboard-updated", ());
    let _ = app.emit("settings-updated", &enriched);
    Ok(enriched)
}

#[tauri::command]
pub fn set_capture_paused(
    app: AppHandle,
    state: State<'_, AppState>,
    paused: bool,
) -> Result<bool, String> {
    sync_pause_state(&app, &state, paused);
    Ok(paused)
}

#[tauri::command]
pub async fn export_backup(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let _guard = BlurHideGuard::new(&state.suppress_blur_hide);
    let json = state.db.export_backup_json(current_unix_seconds())?;
    let app_handle = app.clone();

    let picked = tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .dialog()
            .file()
            .set_title("Export Egg Basket Backup")
            .set_file_name("egg-basket-backup.json")
            .add_filter("JSON Backup", &["json"])
            .blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_focus();
    }

    let Some(file_path) = picked else {
        return Ok(None);
    };

    let path = file_path
        .into_path()
        .map_err(|e| format!("Unsupported export path: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("Failed to write backup file: {e}"))?;
    Ok(Some(path.display().to_string()))
}

#[tauri::command]
pub async fn import_backup(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<usize>, String> {
    let _guard = BlurHideGuard::new(&state.suppress_blur_hide);
    let app_handle = app.clone();

    let picked = tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .dialog()
            .file()
            .set_title("Import Egg Basket Backup")
            .add_filter("JSON Backup", &["json"])
            .blocking_pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_focus();
    }

    let Some(file_path) = picked else {
        return Ok(None);
    };

    let path = file_path
        .into_path()
        .map_err(|e| format!("Unsupported import path: {e}"))?;
    let raw =
        std::fs::read_to_string(&path).map_err(|e| format!("Failed to read backup file: {e}"))?;
    let imported = state.db.import_backup_json(&raw, current_unix_seconds())?;
    let settings = state.db.get_settings()?;

    let previous_hotkey = state
        .active_hotkey
        .lock()
        .map_err(|e| e.to_string())?
        .clone();
    if settings.hotkey != previous_hotkey && Shortcut::from_str(&settings.hotkey).is_ok() {
        let _ = app.global_shortcut().unregister_all();
        if register_global_hotkey(&app, &settings.hotkey).is_ok() {
            if let Ok(mut guard) = state.active_hotkey.lock() {
                *guard = settings.hotkey.clone();
            }
        } else {
            let _ = register_global_hotkey(&app, &previous_hotkey);
        }
    }

    let enriched = enrich_settings(&app, &state, settings);
    let _ = app.emit("clipboard-updated", ());
    let _ = app.emit("settings-updated", &enriched);
    Ok(Some(imported))
}

#[tauri::command]
pub fn check_ocr_available() -> bool {
    ocr::is_tesseract_available()
}

#[tauri::command]
pub fn hide_overlay(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    hide_main_window(&app, &state);
    Ok(())
}
