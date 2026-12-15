use std::io::Cursor;
use std::path::Path;
use std::sync::Mutex;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use image::ImageFormat;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const MAX_HISTORY_ITEMS: usize = 100;
pub const SENSITIVE_TTL_SECONDS: i64 = 600;
const AUTO_PURGE_KEY: &str = "auto_purge_sensitive";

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
    pub full_text: Option<String>,
    pub has_html: bool,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub thumbnail_data_url: Option<String>,
    pub is_sensitive: bool,
    pub secret_kind: Option<String>,
    pub created_at: i64,
    pub expires_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppSettings {
    pub auto_purge_sensitive: bool,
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
                created_at INTEGER NOT NULL,
                expires_at INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_clipboard_created ON clipboard_items (created_at DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_clipboard_expires ON clipboard_items (expires_at);
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );",
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES (?1, ?2)",
            params![AUTO_PURGE_KEY, "1"],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn upsert_entry(&self, entry: NewClipboardEntry, now: i64) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let auto_purge = read_auto_purge_flag(&conn)?;
        let expires_at = if entry.is_sensitive && auto_purge {
            Some(now + SENSITIVE_TTL_SECONDS)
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
                created_at,
                expires_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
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
                expires_at = excluded.expires_at",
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

        conn.execute(
            "DELETE FROM clipboard_items
             WHERE id NOT IN (
                 SELECT id FROM clipboard_items
                 ORDER BY created_at DESC, id DESC
                 LIMIT ?1
             )",
            params![MAX_HISTORY_ITEMS as i64],
        )
        .map_err(|e| e.to_string())?;

        Ok(id)
    }

    pub fn list_items(
        &self,
        query: Option<&str>,
        kind: Option<&str>,
        only_sensitive: bool,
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
                    created_at,
                    expires_at
                 FROM clipboard_items
                 ORDER BY created_at DESC, id DESC",
            )
            .map_err(|e| e.to_string())?;

        let normalized_query = query
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_lowercase);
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
                    created_at: row.get(9)?,
                    expires_at: row.get(10)?,
                })
            })
            .map_err(|e| e.to_string())?;

        let mut items = Vec::new();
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
            if let Some(ref q) = normalized_query {
                let text_match = row
                    .plain_text
                    .as_deref()
                    .map(|t| t.to_lowercase().contains(q))
                    .unwrap_or(false);
                let secret_match = row
                    .secret_kind
                    .as_deref()
                    .map(|s| s.to_lowercase().contains(q))
                    .unwrap_or(false);
                let kind_match = content_kind.as_str().contains(q);
                if !text_match && !secret_match && !kind_match {
                    continue;
                }
            }

            let thumbnail_data_url = match content_kind {
                ContentKind::Image => row.image_blob.as_deref().and_then(build_thumbnail_data_url),
                _ => None,
            };

            let preview_text = match content_kind {
                ContentKind::Image => match (row.image_width, row.image_height) {
                    (Some(w), Some(h)) => format!("Image ({w} × {h})"),
                    _ => "Clipboard Image".to_string(),
                },
                ContentKind::Text | ContentKind::Html => build_preview(row.plain_text.as_deref().unwrap_or("")),
            };

            items.push(ClipboardItemDto {
                id: row.id,
                content_type: content_kind,
                preview_text,
                full_text: row.plain_text,
                has_html: row.html_content.is_some(),
                image_width: row.image_width,
                image_height: row.image_height,
                thumbnail_data_url,
                is_sensitive: row.is_sensitive,
                secret_kind: row.secret_kind,
                created_at: row.created_at,
                expires_at: row.expires_at,
            });
        }

        Ok(items)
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

    pub fn delete_entry(&self, id: i64) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let deleted = conn
            .execute("DELETE FROM clipboard_items WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(deleted > 0)
    }

    pub fn clear_all(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM clipboard_items", [])
            .map_err(|e| e.to_string())?;
        Ok(())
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
                 WHERE expires_at IS NOT NULL AND expires_at <= ?1",
            )
            .map_err(|e| e.to_string())?;
        let hashes: Vec<String> = stmt
            .query_map(params![now], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<String>, _>>()
            .map_err(|e| e.to_string())?;

        if !hashes.is_empty() {
            conn.execute(
                "DELETE FROM clipboard_items WHERE expires_at IS NOT NULL AND expires_at <= ?1",
                params![now],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(hashes)
    }

    pub fn get_settings(&self) -> Result<AppSettings, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        Ok(AppSettings {
            auto_purge_sensitive: read_auto_purge_flag(&conn)?,
        })
    }

    pub fn set_auto_purge_sensitive(&self, enabled: bool, now: i64) -> Result<AppSettings, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![AUTO_PURGE_KEY, if enabled { "1" } else { "0" }],
        )
        .map_err(|e| e.to_string())?;

        if enabled {
            conn.execute(
                "UPDATE clipboard_items
                 SET expires_at = created_at + ?1
                 WHERE is_sensitive = 1 AND expires_at IS NULL",
                params![SENSITIVE_TTL_SECONDS],
            )
            .map_err(|e| e.to_string())?;
            conn.execute(
                "DELETE FROM clipboard_items
                 WHERE expires_at IS NOT NULL AND expires_at <= ?1",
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

        Ok(AppSettings {
            auto_purge_sensitive: enabled,
        })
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
    created_at: i64,
    expires_at: Option<i64>,
}

fn read_auto_purge_flag(conn: &Connection) -> Result<bool, String> {
    let val: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![AUTO_PURGE_KEY],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(val.as_deref() != Some("0"))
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
    fn deduplicates_and_caps_at_100_unique_entries() {
        let db = Database::open_in_memory().unwrap();
        for idx in 0..115 {
            let entry = sample_text_entry(&format!("hash-{idx}"), &format!("item {idx}"), false);
            db.upsert_entry(entry, 1000 + idx).unwrap();
        }
        let items = db.list_items(None, None, false).unwrap();
        assert_eq!(items.len(), MAX_HISTORY_ITEMS);
        assert_eq!(items[0].preview_text, "item 114");
        assert_eq!(items[99].preview_text, "item 15");

        let bump = sample_text_entry("hash-20", "item 20", false);
        db.upsert_entry(bump, 2000).unwrap();
        let updated = db.list_items(None, None, false).unwrap();
        assert_eq!(updated.len(), MAX_HISTORY_ITEMS);
        assert_eq!(updated[0].preview_text, "item 20");
    }

    #[test]
    fn searches_and_filters_items() {
        let db = Database::open_in_memory().unwrap();
        db.upsert_entry(sample_text_entry("h1", "hello world", false), 100)
            .unwrap();
        db.upsert_entry(sample_text_entry("h2", "AKIAIOSFODNN7EXAMPLE", true), 200)
            .unwrap();
        let all_secrets = db.list_items(None, None, true).unwrap();
        assert_eq!(all_secrets.len(), 1);
        assert_eq!(all_secrets[0].secret_kind.as_deref(), Some("AWS Access Key"));

        let searched = db.list_items(Some("HELLO"), None, false).unwrap();
        assert_eq!(searched.len(), 1);
        assert_eq!(searched[0].preview_text, "hello world");
    }

    #[test]
    fn purges_expired_sensitive_items_and_toggles_ttl() {
        let db = Database::open_in_memory().unwrap();
        db.upsert_entry(sample_text_entry("s1", "AKIAIOSFODNN7EXAMPLE", true), 1000)
            .unwrap();
        db.upsert_entry(sample_text_entry("n1", "regular text", false), 1000)
            .unwrap();

        let purged_early = db.purge_expired(1599).unwrap();
        assert!(purged_early.is_empty());

        let settings = db.set_auto_purge_sensitive(false, 1599).unwrap();
        assert!(!settings.auto_purge_sensitive);
        let items_disabled = db.list_items(None, None, false).unwrap();
        assert!(items_disabled.iter().all(|item| item.expires_at.is_none()));

        db.set_auto_purge_sensitive(true, 1599).unwrap();
        let purged_late = db.purge_expired(1600).unwrap();
        assert_eq!(purged_late, vec!["s1".to_string()]);

        let remaining = db.list_items(None, None, false).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].preview_text, "regular text");
    }
}
