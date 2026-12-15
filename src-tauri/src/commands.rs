use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, State};

use crate::clipboard::{
    current_unix_seconds, detect_secret, hash_text_entry, simulate_paste, strip_html,
    ClipboardController,
};
use crate::db::{AppSettings, ClipboardItemDto, ContentKind, Database, NewClipboardEntry};
use crate::ocr;

pub struct AppState {
    pub db: Arc<Database>,
    pub clipboard: Arc<ClipboardController>,
    pub last_hidden_at: Mutex<Option<Instant>>,
}

pub fn hide_main_window(app: &AppHandle, state: &AppState) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
        if let Ok(mut guard) = state.last_hidden_at.lock() {
            *guard = Some(Instant::now());
        }
    }
}

#[tauri::command]
pub fn list_items(
    state: State<'_, AppState>,
    query: Option<String>,
    kind: Option<String>,
    only_sensitive: bool,
) -> Result<Vec<ClipboardItemDto>, String> {
    state
        .db
        .list_items(query.as_deref(), kind.as_deref(), only_sensitive)
}

#[tauri::command]
pub async fn paste_item(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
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
                _ => strip_html(&record.html_content.unwrap_or_default()),
            };
            state.clipboard.write_plain_text(&plain)?;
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
pub async fn ocr_item(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    paste_after: bool,
) -> Result<String, String> {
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
        content_hash: hash_text_entry(ContentKind::Text, &extracted, None),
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
pub fn clear_history(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.db.clear_all()?;
    let _ = app.emit("clipboard-updated", ());
    Ok(())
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
pub fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state.db.get_settings()
}

#[tauri::command]
pub fn set_auto_purge_sensitive(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<AppSettings, String> {
    let updated = state
        .db
        .set_auto_purge_sensitive(enabled, current_unix_seconds())?;
    let _ = app.emit("clipboard-updated", ());
    Ok(updated)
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
