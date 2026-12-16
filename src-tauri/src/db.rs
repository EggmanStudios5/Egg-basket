use std::io::Cursor;
use std::path::Path;
use std::sync::Mutex;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use image::ImageFormat;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const DEFAULT_MAX_HISTORY_ITEMS: u32 = 200;
pub const MIN_HISTORY_ITEMS: u32 = 10;
pub const MAX_HISTORY_ITEMS_LIMIT: u32 = 5000;
pub const DEFAULT_SECRET_PURGE_MINUTES: u32 = 10;
pub const MIN_SECRET_PURGE_MINUTES: u32 = 1;
pub const MAX_SECRET_PURGE_MINUTES: u32 = 1440;

const HOTKEY_KEY: &str = "hotkey";
const MAX_HISTORY_ITEMS_KEY: &str = "max_history_items";
const OCR_ENABLED_KEY: &str = "ocr_enabled";
const AUTO_PURGE_KEY: &str = "auto_purge_sensitive";
const SECRET_PURGE_MINUTES_KEY: &str = "secret_purge_minutes";

pub fn default_hotkey() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "Cmd+Shift+V"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Ctrl+Shift+V"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentKind {
    Text,
    Html,
    Image,
}

impl ContentKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ContentKind::Text => "text",
            ContentKind::Html => "html",
            ContentKind::Image => "image",
        }
    }

    pub fn from_db(value: &str) -> Result<Self, String> {
        match value {
            "text" => Ok(ContentKind::Text),
            "html" => Ok(ContentKind::Html),
            "image" => Ok(ContentKind::Image),
            other => Err(format!("Unknown content kind: {other}")),
        }
    }
}

#[derive(Debug, Clone)]
pub struct NewClipboardEntry {
    pub content_hash: String,
    pub content_type: ContentKind,
    pub plain_text: Option<String>,
    pub html_content: Option<String>,
    pub image_blob: Option<Vec<u8>>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub is_sensitive: bool,
    pub secret_kind: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ClipboardEntryRecord {
    pub content_type: ContentKind,
    pub plain_text: Option<String>,
    pub html_content: Option<String>,
    pub image_blob: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClipboardItemDto {
    pub id: i64,
    pub content_type: ContentKind,
    pub preview_text: String,
    pub masked_preview: Option<String>,
    pub full_text: Option<String>,
    pub has_html: bool,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub thumbnail_data_url: Option<String>,
    pub is_sensitive: bool,
    pub secret_kind: Option<String>,
    pub is_pinned: bool,
    pub created_at: i64,
    pub expires_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppSettings {
    pub hotkey: String,
    pub max_history_items: u32,
    pub ocr_enabled: bool,
    pub auto_purge_sensitive: bool,
    pub secret_purge_minutes: u32,
    pub launch_on_startup: bool,
    pub capture_paused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupSettings {
    pub hotkey: String,
    pub max_history_items: u32,
    pub ocr_enabled: bool,
    pub auto_purge_sensitive: bool,
    pub secret_purge_minutes: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupItem {
    pub content_hash: String,
    pub content_type: ContentKind,
    pub plain_text: Option<String>,
    pub html_content: Option<String>,
    pub image_base64: Option<String>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub is_sensitive: bool,
    pub secret_kind: Option<String>,
    pub is_pinned: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupPayload {
    pub version: u32,
    pub app: String,
    pub exported_at: i64,
    pub settings: BackupSettings,
    pub items: Vec<BackupItem>,
}

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS clipboard_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                content_hash TEXT NOT NULL UNIQUE,
                content_type TEXT NOT NULL,
                plain_text TEXT,
                html_content TEXT,
                image_blob BLOB,
                image_width INTEGER,
                image_height INTEGER,
                is_sensitive INTEGER NOT NULL DEFAULT 0,
                secret_kind TEXT,
                is_pinned INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                expires_at INTEGER
            );
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );",
        )
        .map_err(|e| e.to_string())?;

        if !column_exists(&conn, "clipboard_items", "is_pinned")? {
            conn.execute(
                "ALTER TABLE clipboard_items ADD COLUMN is_pinned INTEGER NOT NULL DEFAULT 0",
                [],
            )
            .map_err(|e| e.to_string())?;
        }

        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_clipboard_created ON clipboard_items (created_at DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_clipboard_order ON clipboard_items (is_pinned DESC, created_at DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_clipboard_expires ON clipboard_items (expires_at);",
        )
        .map_err(|e| e.to_string())?;

        seed_default_setting(&conn, HOTKEY_KEY, default_hotkey())?;
        seed_default_setting(
            &conn,
            MAX_HISTORY_ITEMS_KEY,
            &DEFAULT_MAX_HISTORY_ITEMS.to_string(),
        )?;
        seed_default_setting(&conn, OCR_ENABLED_KEY, "1")?;
        seed_default_setting(&conn, AUTO_PURGE_KEY, "1")?;
        seed_default_setting(
            &conn,
            SECRET_PURGE_MINUTES_KEY,
            &DEFAULT_SECRET_PURGE_MINUTES.to_string(),
        )?;
        Ok(())
    }

    pub fn upsert_entry(&self, entry: NewClipboardEntry, now: i64) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let auto_purge = read_bool_setting(&conn, AUTO_PURGE_KEY, true)?;
        let purge_minutes = read_u32_setting(
            &conn,
            SECRET_PURGE_MINUTES_KEY,
            DEFAULT_SECRET_PURGE_MINUTES,
            MIN_SECRET_PURGE_MINUTES,
            MAX_SECRET_PURGE_MINUTES,
        )?;
        let max_items = read_u32_setting(
            &conn,
            MAX_HISTORY_ITEMS_KEY,
            DEFAULT_MAX_HISTORY_ITEMS,
            MIN_HISTORY_ITEMS,
            MAX_HISTORY_ITEMS_LIMIT,
        )?;

        let expires_at = if entry.is_sensitive && auto_purge {
            Some(now + i64::from(purge_minutes) * 60)
        } else {
            None
        };

        conn.execute(
            "INSERT INTO clipboard_items (
                content_hash,
                content_type,
                plain_text,
                html_content,
                image_blob,
                image_width,
                image_height,
                is_sensitive,
                secret_kind,
                is_pinned,
                created_at,
                expires_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, ?11)
            ON CONFLICT(content_hash) DO UPDATE SET
                content_type = excluded.content_type,
                plain_text = excluded.plain_text,
                html_content = excluded.html_content,
                image_blob = excluded.image_blob,
                image_width = excluded.image_width,
                image_height = excluded.image_height,
                is_sensitive = excluded.is_sensitive,
                secret_kind = excluded.secret_kind,
                created_at = excluded.created_at,
                expires_at = CASE WHEN clipboard_items.is_pinned = 1 THEN NULL ELSE excluded.expires_at END",
            params![
                entry.content_hash,
                entry.content_type.as_str(),
                entry.plain_text,
                entry.html_content,
                entry.image_blob,
                entry.image_width.map(|v| v as i64),
                entry.image_height.map(|v| v as i64),
                if entry.is_sensitive { 1_i64 } else { 0_i64 },
                entry.secret_kind,
                now,
                expires_at
            ],
        )
        .map_err(|e| e.to_string())?;

        let id: i64 = conn
            .query_row(
                "SELECT id FROM clipboard_items WHERE content_hash = ?1",
                params![entry.content_hash],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;

        trim_unpinned_items(&conn, max_items)?;
        Ok(id)
    }

    pub fn list_items(
        &self,
        query: Option<&str>,
        kind: Option<&str>,
        only_sensitive: bool,
        only_pinned: bool,
    ) -> Result<Vec<ClipboardItemDto>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT
                    id,
                    content_type,
                    plain_text,
                    html_content,
                    image_blob,
                    image_width,
                    image_height,
                    is_sensitive,
                    secret_kind,
                    is_pinned,
                    created_at,
                    expires_at
                 FROM clipboard_items
                 ORDER BY is_pinned DESC, created_at DESC, id DESC",
            )
            .map_err(|e| e.to_string())?;

        let normalized_query = query
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_string);
        let normalized_kind = kind.map(str::trim).filter(|k| !k.is_empty() && *k != "all");

        let rows = stmt
            .query_map([], |row| {
                Ok(RawListRow {
                    id: row.get(0)?,
                    content_type: row.get(1)?,
                    plain_text: row.get(2)?,
                    html_content: row.get(3)?,
                    image_blob: row.get(4)?,
                    image_width: row.get::<_, Option<i64>>(5)?.map(|v| v as u32),
                    image_height: row.get::<_, Option<i64>>(6)?.map(|v| v as u32),
                    is_sensitive: row.get::<_, i64>(7)? != 0,
                    secret_kind: row.get(8)?,
                    is_pinned: row.get::<_, i64>(9)? != 0,
                    created_at: row.get(10)?,
                    expires_at: row.get(11)?,
                })
            })
            .map_err(|e| e.to_string())?;

        let mut scored_items: Vec<(i64, ClipboardItemDto)> = Vec::new();
        for row_result in rows {
            let row = row_result.map_err(|e| e.to_string())?;
            let content_kind = ContentKind::from_db(&row.content_type)?;

            if let Some(target_kind) = normalized_kind {
                if content_kind.as_str() != target_kind {
                    continue;
                }
            }
            if only_sensitive && !row.is_sensitive {
                continue;
            }
            if only_pinned && !row.is_pinned {
                continue;
            }

            let score = if let Some(ref q) = normalized_query {
                let text_score = row
                    .plain_text
                    .as_deref()
                    .and_then(|t| fuzzy_score(q, t));
                let secret_score = row
                    .secret_kind
                    .as_deref()
                    .and_then(|s| fuzzy_score(q, s));
                let kind_score = fuzzy_score(q, content_kind.as_str());
                let best = [text_score, secret_score, kind_score]
                    .into_iter()
                    .flatten()
                    .max();
                match best {
                    Some(val) => val,
                    None => continue,
                }
            } else {
                0
            };

            let thumbnail_data_url = match content_kind {
                ContentKind::Image => row.image_blob.as_deref().and_then(build_thumbnail_data_url),
                _ => None,
            };

            let preview_text = match content_kind {
                ContentKind::Image => match (row.image_width, row.image_height) {
                    (Some(w), Some(h)) => format!("Image ({w} × {h})"),
                    _ => "Clipboard Image".to_string(),
                },
                ContentKind::Text | ContentKind::Html => {
                    build_preview(row.plain_text.as_deref().unwrap_or(""))
                }
            };

            let masked_preview = if row.is_sensitive {
                row.plain_text.as_deref().map(crate::secrets::mask_secret)
            } else {
                None
            };

            scored_items.push((
                score,
                ClipboardItemDto {
                    id: row.id,
                    content_type: content_kind,
                    preview_text,
                    masked_preview,
                    full_text: row.plain_text,
                    has_html: row.html_content.is_some(),
                    image_width: row.image_width,
                    image_height: row.image_height,
                    thumbnail_data_url,
                    is_sensitive: row.is_sensitive,
                    secret_kind: row.secret_kind,
                    is_pinned: row.is_pinned,
                    created_at: row.created_at,
                    expires_at: row.expires_at,
                },
            ));
        }

        if normalized_query.is_some() {
            scored_items.sort_by(|a, b| {
                b.1.is_pinned
                    .cmp(&a.1.is_pinned)
                    .then_with(|| b.0.cmp(&a.0))
                    .then_with(|| b.1.created_at.cmp(&a.1.created_at))
                    .then_with(|| b.1.id.cmp(&a.1.id))
            });
        }

        Ok(scored_items.into_iter().map(|(_, item)| item).collect())
    }

    pub fn get_entry(&self, id: i64) -> Result<Option<ClipboardEntryRecord>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let row = conn
            .query_row(
                "SELECT
                    content_type,
                    plain_text,
                    html_content,
                    image_blob
                 FROM clipboard_items
                 WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<Vec<u8>>>(3)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| e.to_string())?;

        match row {
            Some((content_type, plain_text, html_content, image_blob)) => {
                Ok(Some(ClipboardEntryRecord {
                    content_type: ContentKind::from_db(&content_type)?,
                    plain_text,
                    html_content,
                    image_blob,
                }))
            }
            None => Ok(None),
        }
    }

    pub fn toggle_pin(&self, id: i64, now: i64) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let row: Option<(i64, i64)> = conn
            .query_row(
                "SELECT is_pinned, is_sensitive FROM clipboard_items WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let Some((current_pinned, is_sensitive)) = row else {
            return Err("Clipboard entry no longer exists.".to_string());
        };

        let next_pinned = current_pinned == 0;
        if next_pinned {
            conn.execute(
                "UPDATE clipboard_items SET is_pinned = 1, expires_at = NULL WHERE id = ?1",
                params![id],
            )
            .map_err(|e| e.to_string())?;
        } else {
            let auto_purge = read_bool_setting(&conn, AUTO_PURGE_KEY, true)?;
            let purge_minutes = read_u32_setting(
                &conn,
                SECRET_PURGE_MINUTES_KEY,
                DEFAULT_SECRET_PURGE_MINUTES,
                MIN_SECRET_PURGE_MINUTES,
                MAX_SECRET_PURGE_MINUTES,
            )?;
            let next_expires = if is_sensitive != 0 && auto_purge {
                Some(now + i64::from(purge_minutes) * 60)
            } else {
                None
            };
            conn.execute(
                "UPDATE clipboard_items SET is_pinned = 0, expires_at = ?1 WHERE id = ?2",
                params![next_expires, id],
            )
            .map_err(|e| e.to_string())?;

            let max_items = read_u32_setting(
                &conn,
                MAX_HISTORY_ITEMS_KEY,
                DEFAULT_MAX_HISTORY_ITEMS,
                MIN_HISTORY_ITEMS,
                MAX_HISTORY_ITEMS_LIMIT,
            )?;
            trim_unpinned_items(&conn, max_items)?;
        }

        Ok(next_pinned)
    }

    pub fn delete_entry(&self, id: i64) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let deleted = conn
            .execute("DELETE FROM clipboard_items WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(deleted > 0)
    }

    pub fn clear_history(&self, include_pinned: bool) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let deleted = if include_pinned {
            conn.execute("DELETE FROM clipboard_items", [])
        } else {
            conn.execute("DELETE FROM clipboard_items WHERE is_pinned = 0", [])
        }
        .map_err(|e| e.to_string())?;
        Ok(deleted)
    }

    pub fn purge_sensitive_now(&self) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT content_hash FROM clipboard_items WHERE is_sensitive = 1")
            .map_err(|e| e.to_string())?;
        let hashes: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<String>, _>>()
            .map_err(|e| e.to_string())?;

        if !hashes.is_empty() {
            conn.execute("DELETE FROM clipboard_items WHERE is_sensitive = 1", [])
                .map_err(|e| e.to_string())?;
        }
        Ok(hashes)
    }

    pub fn purge_expired(&self, now: i64) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT content_hash FROM clipboard_items
                 WHERE is_pinned = 0 AND expires_at IS NOT NULL AND expires_at <= ?1",
            )
            .map_err(|e| e.to_string())?;
        let hashes: Vec<String> = stmt
            .query_map(params![now], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<String>, _>>()
            .map_err(|e| e.to_string())?;

        if !hashes.is_empty() {
            conn.execute(
                "DELETE FROM clipboard_items
                 WHERE is_pinned = 0 AND expires_at IS NOT NULL AND expires_at <= ?1",
                params![now],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(hashes)
    }

    pub fn get_settings(&self) -> Result<AppSettings, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        read_persisted_settings(&conn)
    }

    pub fn save_settings(
        &self,
        hotkey: &str,
        max_history_items: u32,
        ocr_enabled: bool,
        auto_purge_sensitive: bool,
        secret_purge_minutes: u32,
        now: i64,
    ) -> Result<AppSettings, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let clamped_items = max_history_items.clamp(MIN_HISTORY_ITEMS, MAX_HISTORY_ITEMS_LIMIT);
        let clamped_minutes =
            secret_purge_minutes.clamp(MIN_SECRET_PURGE_MINUTES, MAX_SECRET_PURGE_MINUTES);
        let cleaned_hotkey = if hotkey.trim().is_empty() {
            default_hotkey().to_string()
        } else {
            hotkey.trim().to_string()
        };

        write_setting(&conn, HOTKEY_KEY, &cleaned_hotkey)?;
        write_setting(&conn, MAX_HISTORY_ITEMS_KEY, &clamped_items.to_string())?;
        write_setting(&conn, OCR_ENABLED_KEY, if ocr_enabled { "1" } else { "0" })?;
        write_setting(
            &conn,
            AUTO_PURGE_KEY,
            if auto_purge_sensitive { "1" } else { "0" },
        )?;
        write_setting(
            &conn,
            SECRET_PURGE_MINUTES_KEY,
            &clamped_minutes.to_string(),
        )?;

        if auto_purge_sensitive {
            conn.execute(
                "UPDATE clipboard_items
                 SET expires_at = created_at + ?1
                 WHERE is_pinned = 0 AND is_sensitive = 1",
                params![i64::from(clamped_minutes) * 60],
            )
            .map_err(|e| e.to_string())?;
            conn.execute(
                "DELETE FROM clipboard_items
                 WHERE is_pinned = 0 AND expires_at IS NOT NULL AND expires_at <= ?1",
                params![now],
            )
            .map_err(|e| e.to_string())?;
        } else {
            conn.execute(
                "UPDATE clipboard_items
                 SET expires_at = NULL
                 WHERE is_sensitive = 1",
                [],
            )
            .map_err(|e| e.to_string())?;
        }

        trim_unpinned_items(&conn, clamped_items)?;
        read_persisted_settings(&conn)
    }

    pub fn export_backup_json(&self, now: i64) -> Result<String, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let current = read_persisted_settings(&conn)?;
        let mut stmt = conn
            .prepare(
                "SELECT
                    content_hash,
                    content_type,
                    plain_text,
                    html_content,
                    image_blob,
                    image_width,
                    image_height,
                    is_sensitive,
                    secret_kind,
                    is_pinned,
                    created_at
                 FROM clipboard_items
                 ORDER BY is_pinned DESC, created_at DESC, id DESC",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], |row| {
                let image_blob: Option<Vec<u8>> = row.get(4)?;
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    image_blob.map(|bytes| STANDARD.encode(bytes)),
                    row.get::<_, Option<i64>>(5)?.map(|v| v as u32),
                    row.get::<_, Option<i64>>(6)?.map(|v| v as u32),
                    row.get::<_, i64>(7)? != 0,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, i64>(9)? != 0,
                    row.get::<_, i64>(10)?,
                ))
            })
            .map_err(|e| e.to_string())?;

        let mut items = Vec::new();
        for row_res in rows {
            let (
                content_hash,
                content_type,
                plain_text,
                html_content,
                image_base64,
                image_width,
                image_height,
                is_sensitive,
                secret_kind,
                is_pinned,
                created_at,
            ) = row_res.map_err(|e| e.to_string())?;

            items.push(BackupItem {
                content_hash,
                content_type: ContentKind::from_db(&content_type)?,
                plain_text,
                html_content,
                image_base64,
                image_width,
                image_height,
                is_sensitive,
                secret_kind,
                is_pinned,
                created_at,
            });
        }

        let payload = BackupPayload {
            version: 1,
            app: "Egg Basket".to_string(),
            exported_at: now,
            settings: BackupSettings {
                hotkey: current.hotkey,
                max_history_items: current.max_history_items,
                ocr_enabled: current.ocr_enabled,
                auto_purge_sensitive: current.auto_purge_sensitive,
                secret_purge_minutes: current.secret_purge_minutes,
            },
            items,
        };

        serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
    }

    pub fn import_backup_json(&self, json: &str, now: i64) -> Result<usize, String> {
        let payload: BackupPayload =
            serde_json::from_str(json).map_err(|e| format!("Invalid backup JSON: {e}"))?;
        if payload.version != 1 {
            return Err(format!("Unsupported backup version: {}", payload.version));
        }

        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let clamped_items = payload
            .settings
            .max_history_items
            .clamp(MIN_HISTORY_ITEMS, MAX_HISTORY_ITEMS_LIMIT);
        let clamped_minutes = payload
            .settings
            .secret_purge_minutes
            .clamp(MIN_SECRET_PURGE_MINUTES, MAX_SECRET_PURGE_MINUTES);
        let cleaned_hotkey = if payload.settings.hotkey.trim().is_empty() {
            default_hotkey().to_string()
        } else {
            payload.settings.hotkey.trim().to_string()
        };

        write_setting(&conn, HOTKEY_KEY, &cleaned_hotkey)?;
        write_setting(&conn, MAX_HISTORY_ITEMS_KEY, &clamped_items.to_string())?;
        write_setting(
            &conn,
            OCR_ENABLED_KEY,
            if payload.settings.ocr_enabled { "1" } else { "0" },
        )?;
        write_setting(
            &conn,
            AUTO_PURGE_KEY,
            if payload.settings.auto_purge_sensitive {
                "1"
            } else {
                "0"
            },
        )?;
        write_setting(
            &conn,
            SECRET_PURGE_MINUTES_KEY,
            &clamped_minutes.to_string(),
        )?;

        let mut imported = 0usize;
        for item in payload.items {
            let image_blob = match item.image_base64 {
                Some(ref encoded) => Some(
                    STANDARD
                        .decode(encoded)
                        .map_err(|e| format!("Invalid base64 image in backup: {e}"))?,
                ),
                None => None,
            };

            let expires_at = if item.is_sensitive
                && !item.is_pinned
                && payload.settings.auto_purge_sensitive
            {
                Some(now + i64::from(clamped_minutes) * 60)
            } else {
                None
            };

            conn.execute(
                "INSERT INTO clipboard_items (
                    content_hash,
                    content_type,
                    plain_text,
                    html_content,
                    image_blob,
                    image_width,
                    image_height,
                    is_sensitive,
                    secret_kind,
                    is_pinned,
                    created_at,
                    expires_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                ON CONFLICT(content_hash) DO UPDATE SET
                    content_type = excluded.content_type,
                    plain_text = excluded.plain_text,
                    html_content = excluded.html_content,
                    image_blob = excluded.image_blob,
                    image_width = excluded.image_width,
                    image_height = excluded.image_height,
                    is_sensitive = excluded.is_sensitive,
                    secret_kind = excluded.secret_kind,
                    is_pinned = MAX(clipboard_items.is_pinned, excluded.is_pinned),
                    created_at = MAX(clipboard_items.created_at, excluded.created_at),
                    expires_at = CASE WHEN MAX(clipboard_items.is_pinned, excluded.is_pinned) = 1 THEN NULL ELSE excluded.expires_at END",
                params![
                    item.content_hash,
                    item.content_type.as_str(),
                    item.plain_text,
                    item.html_content,
                    image_blob,
                    item.image_width.map(|v| v as i64),
                    item.image_height.map(|v| v as i64),
                    if item.is_sensitive { 1_i64 } else { 0_i64 },
                    item.secret_kind,
                    if item.is_pinned { 1_i64 } else { 0_i64 },
                    item.created_at,
                    expires_at
                ],
            )
            .map_err(|e| e.to_string())?;
            imported += 1;
        }

        trim_unpinned_items(&conn, clamped_items)?;
        Ok(imported)
    }
}

struct RawListRow {
    id: i64,
    content_type: String,
    plain_text: Option<String>,
    html_content: Option<String>,
    image_blob: Option<Vec<u8>>,
    image_width: Option<u32>,
    image_height: Option<u32>,
    is_sensitive: bool,
    secret_kind: Option<String>,
    is_pinned: bool,
    created_at: i64,
    expires_at: Option<i64>,
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool, String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|e| e.to_string())?;
    let cols = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| e.to_string())?;
    for col_res in cols {
        if col_res.map_err(|e| e.to_string())? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

fn seed_default_setting(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT OR IGNORE INTO settings (key, value) VALUES (?1, ?2)",
        params![key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn write_setting(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn read_string_setting(conn: &Connection, key: &str, default: &str) -> Result<String, String> {
    let val: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(val.filter(|v| !v.trim().is_empty()).unwrap_or_else(|| default.to_string()))
}

fn read_bool_setting(conn: &Connection, key: &str, default: bool) -> Result<bool, String> {
    let val: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(match val.as_deref() {
        Some("1") => true,
        Some("0") => false,
        _ => default,
    })
}

fn read_u32_setting(
    conn: &Connection,
    key: &str,
    default: u32,
    min: u32,
    max: u32,
) -> Result<u32, String> {
    let val: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let parsed = val.and_then(|v| v.parse::<u32>().ok()).unwrap_or(default);
    Ok(parsed.clamp(min, max))
}

fn read_persisted_settings(conn: &Connection) -> Result<AppSettings, String> {
    Ok(AppSettings {
        hotkey: read_string_setting(conn, HOTKEY_KEY, default_hotkey())?,
        max_history_items: read_u32_setting(
            conn,
            MAX_HISTORY_ITEMS_KEY,
            DEFAULT_MAX_HISTORY_ITEMS,
            MIN_HISTORY_ITEMS,
            MAX_HISTORY_ITEMS_LIMIT,
        )?,
        ocr_enabled: read_bool_setting(conn, OCR_ENABLED_KEY, true)?,
        auto_purge_sensitive: read_bool_setting(conn, AUTO_PURGE_KEY, true)?,
        secret_purge_minutes: read_u32_setting(
            conn,
            SECRET_PURGE_MINUTES_KEY,
            DEFAULT_SECRET_PURGE_MINUTES,
            MIN_SECRET_PURGE_MINUTES,
            MAX_SECRET_PURGE_MINUTES,
        )?,
        launch_on_startup: false,
        capture_paused: false,
    })
}

fn trim_unpinned_items(conn: &Connection, max_items: u32) -> Result<(), String> {
    conn.execute(
        "DELETE FROM clipboard_items
         WHERE is_pinned = 0
           AND id NOT IN (
               SELECT id FROM clipboard_items
               WHERE is_pinned = 0
               ORDER BY created_at DESC, id DESC
               LIMIT ?1
           )",
        params![i64::from(max_items)],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i64> {
    let needle: Vec<char> = query
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if needle.is_empty() {
        return Some(0);
    }

    let haystack_lower = candidate.to_lowercase();
    let needle_trimmed = query.trim().to_lowercase();
    if let Some(pos) = haystack_lower.find(&needle_trimmed) {
        let pos_bonus = (200 - pos.min(200) as i64).max(0);
        let len_penalty = (haystack_lower.chars().count().min(300) as i64) / 4;
        return Some(10_000 + pos_bonus - len_penalty);
    }

    let hay: Vec<char> = haystack_lower.chars().collect();
    let mut score: i64 = 0;
    let mut needle_idx = 0usize;
    let mut prev_match_idx: Option<usize> = None;

    for (idx, ch) in hay.iter().enumerate() {
        if *ch == needle[needle_idx] {
            score += 10;
            if let Some(prev) = prev_match_idx {
                if idx == prev + 1 {
                    score += 24;
                } else {
                    let gap = (idx - prev - 1) as i64;
                    score -= gap.min(8);
                }
            } else {
                score += (40 - idx.min(40) as i64).max(0);
            }
            if idx == 0 || !hay[idx - 1].is_alphanumeric() {
                score += 16;
            }
            prev_match_idx = Some(idx);
            needle_idx += 1;
            if needle_idx == needle.len() {
                return Some(score);
            }
        }
    }

    None
}

fn build_preview(text: &str) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let preview: String = chars.by_ref().take(160).collect();
    if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    }
}

pub fn build_thumbnail_data_url(png_bytes: &[u8]) -> Option<String> {
    let img = image::load_from_memory_with_format(png_bytes, ImageFormat::Png).ok()?;
    let thumb = img.thumbnail(160, 96);
    let mut out = Cursor::new(Vec::new());
    thumb.write_to(&mut out, ImageFormat::Png).ok()?;
    let encoded = STANDARD.encode(out.into_inner());
    Some(format!("data:image/png;base64,{encoded}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_text_entry(hash: &str, text: &str, sensitive: bool) -> NewClipboardEntry {
        NewClipboardEntry {
            content_hash: hash.to_string(),
            content_type: ContentKind::Text,
            plain_text: Some(text.to_string()),
            html_content: None,
            image_blob: None,
            image_width: None,
            image_height: None,
            is_sensitive: sensitive,
            secret_kind: if sensitive {
                Some("AWS Access Key".to_string())
            } else {
                None
            },
        }
    }

    #[test]
    fn deduplicates_and_caps_at_200_unpinned_entries_while_preserving_pinned() {
        let db = Database::open_in_memory().unwrap();
        let pinned_id = db
            .upsert_entry(sample_text_entry("pinned-hash", "pinned secret recipe", false), 50)
            .unwrap();
        assert!(db.toggle_pin(pinned_id, 50).unwrap());

        for idx in 0..215 {
            let entry = sample_text_entry(&format!("hash-{idx}"), &format!("item {idx}"), false);
            db.upsert_entry(entry, 1000 + idx).unwrap();
        }
        let items = db.list_items(None, None, false, false).unwrap();
        assert_eq!(items.len(), DEFAULT_MAX_HISTORY_ITEMS as usize + 1);
        assert_eq!(items[0].preview_text, "pinned secret recipe");
        assert!(items[0].is_pinned);
        assert_eq!(items[1].preview_text, "item 214");
        assert_eq!(items[200].preview_text, "item 15");

        let bump = sample_text_entry("hash-20", "item 20", false);
        db.upsert_entry(bump, 2000).unwrap();
        let updated = db.list_items(None, None, false, false).unwrap();
        assert_eq!(updated.len(), DEFAULT_MAX_HISTORY_ITEMS as usize + 1);
        assert_eq!(updated[1].preview_text, "item 20");
    }

    #[test]
    fn fuzzy_searches_and_filters_items() {
        let db = Database::open_in_memory().unwrap();
        db.upsert_entry(sample_text_entry("h1", "Egg Basket Configuration", false), 100)
            .unwrap();
        let aws_sample = format!("{}IOSFODNN7EXAMPLE", "AKIA");
        db.upsert_entry(sample_text_entry("h2", &aws_sample, true), 200)
            .unwrap();

        let all_secrets = db.list_items(None, None, true, false).unwrap();
        assert_eq!(all_secrets.len(), 1);
        assert_eq!(all_secrets[0].secret_kind.as_deref(), Some("AWS Access Key"));

        let fuzzy = db.list_items(Some("egbcfg"), None, false, false).unwrap();
        assert_eq!(fuzzy.len(), 1);
        assert_eq!(fuzzy[0].preview_text, "Egg Basket Configuration");
    }

    #[test]
    fn purges_expired_unpinned_sensitive_items_and_respects_pin_and_ttl() {
        let db = Database::open_in_memory().unwrap();
        let secret_one = format!("{}IOSFODNN7EXAMPLE", "AKIA");
        let secret_two = format!("{}IOSFODNN7PINNED1", "AKIA");
        let s1 = db
            .upsert_entry(sample_text_entry("s1", &secret_one, true), 1000)
            .unwrap();
        let s2 = db
            .upsert_entry(sample_text_entry("s2", &secret_two, true), 1000)
            .unwrap();
        db.toggle_pin(s2, 1000).unwrap();

        assert!(db.purge_expired(1599).unwrap().is_empty());

        let settings = db
            .save_settings(default_hotkey(), 200, true, false, 10, 1599)
            .unwrap();
        assert!(!settings.auto_purge_sensitive);
        let items_disabled = db.list_items(None, None, false, false).unwrap();
        assert!(items_disabled.iter().all(|item| item.expires_at.is_none()));

        db.save_settings(default_hotkey(), 200, true, true, 10, 1599)
            .unwrap();
        assert!(db.purge_expired(1599).unwrap().is_empty());
        let purged_late = db.purge_expired(1600).unwrap();
        assert_eq!(purged_late, vec!["s1".to_string()]);

        let remaining = db.list_items(None, None, false, false).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, s2);
        assert!(remaining[0].is_pinned);

        assert!(!db.toggle_pin(s2, 2000).unwrap());
        assert!(db.purge_expired(2599).unwrap().is_empty());
        assert_eq!(db.purge_expired(2600).unwrap(), vec!["s2".to_string()]);
        let _ = s1;
    }

    #[test]
    fn exports_and_imports_backup_json_with_images_and_pins() {
        let db = Database::open_in_memory().unwrap();
        let png_bytes = vec![137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 0];
        let text_id = db
            .upsert_entry(sample_text_entry("txt1", "hello backup", false), 500)
            .unwrap();
        db.toggle_pin(text_id, 500).unwrap();
        db.upsert_entry(
            NewClipboardEntry {
                content_hash: "img1".to_string(),
                content_type: ContentKind::Image,
                plain_text: None,
                html_content: None,
                image_blob: Some(png_bytes.clone()),
                image_width: Some(10),
                image_height: Some(10),
                is_sensitive: false,
                secret_kind: None,
            },
            600,
        )
        .unwrap();
        db.save_settings("Ctrl+Alt+V", 150, false, true, 15, 700)
            .unwrap();

        let json = db.export_backup_json(700).unwrap();

        let restored = Database::open_in_memory().unwrap();
        let count = restored.import_backup_json(&json, 800).unwrap();
        assert_eq!(count, 2);

        let restored_settings = restored.get_settings().unwrap();
        assert_eq!(restored_settings.hotkey, "Ctrl+Alt+V");
        assert_eq!(restored_settings.max_history_items, 150);
        assert!(!restored_settings.ocr_enabled);
        assert_eq!(restored_settings.secret_purge_minutes, 15);

        let items = restored.list_items(None, None, false, false).unwrap();
        assert_eq!(items.len(), 2);
        assert!(items[0].is_pinned);
        assert_eq!(items[0].preview_text, "hello backup");
        assert_eq!(items[1].content_type, ContentKind::Image);
    }
}
