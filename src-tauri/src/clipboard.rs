use std::borrow::Cow;
use std::io::Cursor;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use arboard::{Clipboard, ImageData};
use enigo::{
    Direction::{Click, Press, Release},
    Enigo, Key, Keyboard, Settings,
};
use image::{ImageBuffer, ImageFormat, Rgba};
use regex::Regex;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};

use crate::db::{ContentKind, Database, NewClipboardEntry};

const POLL_INTERVAL_MS: u64 = 350;
const EXPIRY_CHECK_TICKS: u32 = 14;

pub fn current_unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub struct ClipboardController {
    clipboard_lock: Mutex<()>,
    suppressed_hash: Mutex<Option<String>>,
}

impl ClipboardController {
    pub fn new() -> Self {
        Self {
            clipboard_lock: Mutex::new(()),
            suppressed_hash: Mutex::new(None),
        }
    }

    pub fn write_plain_text(&self, text: &str) -> Result<(), String> {
        let _guard = self.clipboard_lock.lock().map_err(|e| e.to_string())?;
        let hash = hash_text_entry(ContentKind::Text, text, None);
        if let Ok(mut suppressed) = self.suppressed_hash.lock() {
            *suppressed = Some(hash);
        }
        let mut clipboard = Clipboard::new().map_err(|e| e.to_string())?;
        clipboard.set_text(text).map_err(|e| e.to_string())
    }

    pub fn write_png_image(&self, png_bytes: &[u8]) -> Result<(), String> {
        let _guard = self.clipboard_lock.lock().map_err(|e| e.to_string())?;
        let decoded = image::load_from_memory_with_format(png_bytes, ImageFormat::Png)
            .map_err(|e| e.to_string())?
            .into_rgba8();
        let (width, height) = decoded.dimensions();
        let raw_pixels = decoded.into_raw();
        let hash = hash_rgba_image(width, height, &raw_pixels);
        if let Ok(mut suppressed) = self.suppressed_hash.lock() {
            *suppressed = Some(hash);
        }
        let mut clipboard = Clipboard::new().map_err(|e| e.to_string())?;
        clipboard
            .set_image(ImageData {
                width: width as usize,
                height: height as usize,
                bytes: Cow::Owned(raw_pixels),
            })
            .map_err(|e| e.to_string())
    }

    pub fn clear_if_matching_hashes(&self, hashes: &[String]) {
        if hashes.is_empty() {
            return;
        }
        let Ok(_guard) = self.clipboard_lock.lock() else {
            return;
        };
        let Ok(mut clipboard) = Clipboard::new() else {
            return;
        };
        if let Some(snapshot) = capture_clipboard_snapshot(&mut clipboard) {
            if hashes.iter().any(|h| h == &snapshot.content_hash) {
                let _ = clipboard.clear();
            }
        }
    }

    fn take_suppressed_if_matches(&self, hash: &str) -> bool {
        let Ok(mut suppressed) = self.suppressed_hash.lock() else {
            return false;
        };
        if suppressed.as_deref() == Some(hash) {
            *suppressed = None;
            true
        } else {
            false
        }
    }

    fn try_capture_snapshot(&self) -> Option<NewClipboardEntry> {
        let _guard = self.clipboard_lock.lock().ok()?;
        let mut clipboard = Clipboard::new().ok()?;
        capture_clipboard_snapshot(&mut clipboard)
    }
}

pub fn detect_secret(text: &str) -> Option<&'static str> {
    static PATTERNS: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    let compiled = PATTERNS.get_or_init(|| {
        vec![
            (
                "AWS Access Key",
                Regex::new(r"\b(?:AKIA|ASIA|ABIA|ACCA)[0-9A-Z]{16}\b").unwrap(),
            ),
            (
                "AWS Secret Key",
                Regex::new(
                    r#"(?i)aws[_\-\s]*secret[_\-\s]*(?:access[_\-\s]*)?key\s*[:=]\s*['"]?[A-Za-z0-9/+=]{40}['"]?"#,
                )
                .unwrap(),
            ),
            (
                "JWT Token",
                Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b")
                    .unwrap(),
            ),
            (
                "Private Key",
                Regex::new(r"-----BEGIN (?:RSA |EC |DSA |OPENSSH |PGP )?PRIVATE KEY-----")
                    .unwrap(),
            ),
            (
                "API Token",
                Regex::new(
                    r"\b(?:gh[pousr]_[A-Za-z0-9]{36,}|sk_(?:live|test)_[0-9A-Za-z]{24,}|xox[baprs]-[0-9A-Za-z-]{10,})\b",
                )
                .unwrap(),
            ),
            (
                ".env Secret",
                Regex::new(
                    r#"(?m)^[ \t]*(?:export[ \t]+)?[A-Z][A-Z0-9_]{2,}=(?:[^\s#]{4,}|"[^"\n]{4,}"|'[^'\n]{4,}')"#,
                )
                .unwrap(),
            ),
        ]
    });

    for (label, regex) in compiled {
        if regex.is_match(text) {
            return Some(*label);
        }
    }
    None
}

pub fn strip_html(input: &str) -> String {
    static BLOCK_CLEANUP: OnceLock<(Regex, Regex, Regex, Regex)> = OnceLock::new();
    let (script_re, style_re, break_re, tag_re) = BLOCK_CLEANUP.get_or_init(|| {
        (
            Regex::new(r"(?is)<script[^>]*>.*?</script>").unwrap(),
            Regex::new(r"(?is)<style[^>]*>.*?</style>").unwrap(),
            Regex::new(r"(?is)<\s*(?:br\s*/?|/\s*(?:p|div|li|tr|h[1-6]|blockquote|pre))\s*>")
                .unwrap(),
            Regex::new(r"(?s)<[^>]+>").unwrap(),
        )
    });

    let without_scripts = script_re.replace_all(input, "");
    let without_styles = style_re.replace_all(&without_scripts, "");
    let with_breaks = break_re.replace_all(&without_styles, "\n");
    let stripped = tag_re.replace_all(&with_breaks, "");
    let decoded = decode_html_entities(&stripped);

    let mut lines = Vec::new();
    let mut previous_empty = false;
    for raw_line in decoded.replace("\r\n", "\n").lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if !previous_empty && !lines.is_empty() {
                lines.push(String::new());
                previous_empty = true;
            }
        } else {
            lines.push(trimmed.to_string());
            previous_empty = false;
        }
    }
    lines.join("\n").trim().to_string()
}

fn decode_html_entities(input: &str) -> String {
    static NUMERIC_ENTITY: OnceLock<Regex> = OnceLock::new();
    let numeric_re = NUMERIC_ENTITY
        .get_or_init(|| Regex::new(r"&#(x[0-9A-Fa-f]+|[0-9]+);").unwrap());

    let named = input
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");

    numeric_re
        .replace_all(&named, |caps: &regex::Captures| {
            let token = &caps[1];
            let code = if let Some(hex_part) = token.strip_prefix('x') {
                u32::from_str_radix(hex_part, 16).ok()
            } else {
                token.parse::<u32>().ok()
            };
            code.and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_default()
        })
        .into_owned()
}

pub fn encode_rgba_to_png(width: usize, height: usize, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let w = u32::try_from(width).map_err(|_| "Image width overflow".to_string())?;
    let h = u32::try_from(height).map_err(|_| "Image height overflow".to_string())?;
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_raw(w, h, bytes.to_vec())
        .ok_or_else(|| "Invalid RGBA image buffer size".to_string())?;
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

pub fn hash_text_entry(kind: ContentKind, plain_text: &str, html: Option<&str>) -> String {
    let mut hasher = Sha256::new();
    hasher.update(kind.as_str().as_bytes());
    hasher.update(b"\0");
    hasher.update(plain_text.as_bytes());
    if let Some(html_body) = html {
        hasher.update(b"\0");
        hasher.update(html_body.as_bytes());
    }
    hex::encode(hasher.finalize())
}

pub fn hash_rgba_image(width: u32, height: u32, rgba: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"image\0");
    hasher.update(width.to_le_bytes());
    hasher.update(height.to_le_bytes());
    hasher.update(rgba);
    hex::encode(hasher.finalize())
}

fn capture_clipboard_snapshot(clipboard: &mut Clipboard) -> Option<NewClipboardEntry> {
    let html_opt = clipboard
        .get()
        .html()
        .ok()
        .filter(|h| !h.trim().is_empty());
    let text_opt = clipboard
        .get()
        .text()
        .ok()
        .filter(|t| !t.trim().is_empty());

    if let Some(html) = html_opt {
        let stripped = strip_html(&html);
        let plain = if let Some(ref text) = text_opt {
            text.clone()
        } else {
            stripped
        };
        if !plain.trim().is_empty() {
            let secret_kind = detect_secret(&plain).map(str::to_string);
            let is_sensitive = secret_kind.is_some();
            let content_hash = hash_text_entry(ContentKind::Html, &plain, Some(&html));
            return Some(NewClipboardEntry {
                content_hash,
                content_type: ContentKind::Html,
                plain_text: Some(plain),
                html_content: Some(html),
                image_blob: None,
                image_width: None,
                image_height: None,
                is_sensitive,
                secret_kind,
            });
        }
    }

    if let Some(text) = text_opt {
        let secret_kind = detect_secret(&text).map(str::to_string);
        let is_sensitive = secret_kind.is_some();
        let content_hash = hash_text_entry(ContentKind::Text, &text, None);
        return Some(NewClipboardEntry {
            content_hash,
            content_type: ContentKind::Text,
            plain_text: Some(text),
            html_content: None,
            image_blob: None,
            image_width: None,
            image_height: None,
            is_sensitive,
            secret_kind,
        });
    }

    if let Ok(image_data) = clipboard.get().image() {
        if image_data.width > 0 && image_data.height > 0 {
            if let Ok(png_bytes) =
                encode_rgba_to_png(image_data.width, image_data.height, &image_data.bytes)
            {
                let width = image_data.width as u32;
                let height = image_data.height as u32;
                let content_hash = hash_rgba_image(width, height, &image_data.bytes);
                return Some(NewClipboardEntry {
                    content_hash,
                    content_type: ContentKind::Image,
                    plain_text: None,
                    html_content: None,
                    image_blob: Some(png_bytes),
                    image_width: Some(width),
                    image_height: Some(height),
                    is_sensitive: false,
                    secret_kind: None,
                });
            }
        }
    }

    None
}

pub fn simulate_paste() -> Result<(), String> {
    let mut enigo = Enigo::new(&Settings::default()).map_err(|e| e.to_string())?;

    #[cfg(target_os = "macos")]
    let modifier = Key::Meta;
    #[cfg(not(target_os = "macos"))]
    let modifier = Key::Control;

    enigo.key(modifier, Press).map_err(|e| e.to_string())?;
    let click_result = enigo.key(Key::Unicode('v'), Click);
    let release_result = enigo.key(modifier, Release);
    click_result.map_err(|e| e.to_string())?;
    release_result.map_err(|e| e.to_string())?;
    Ok(())
}

pub fn spawn_watcher(app: AppHandle, db: Arc<Database>, controller: Arc<ClipboardController>) {
    std::thread::spawn(move || {
        let mut last_hash: Option<String> = None;
        let mut tick_count: u32 = 0;

        loop {
            if let Some(entry) = controller.try_capture_snapshot() {
                let current_hash = entry.content_hash.clone();
                if last_hash.as_deref() != Some(&current_hash) {
                    last_hash = Some(current_hash.clone());
                    if !controller.take_suppressed_if_matches(&current_hash)
                        && db.upsert_entry(entry, current_unix_seconds()).is_ok()
                    {
                        let _ = app.emit("clipboard-updated", ());
                    }
                }
            }

            tick_count = tick_count.wrapping_add(1);
            if tick_count.is_multiple_of(EXPIRY_CHECK_TICKS) {
                if let Ok(purged_hashes) = db.purge_expired(current_unix_seconds()) {
                    if !purged_hashes.is_empty() {
                        controller.clear_if_matching_hashes(&purged_hashes);
                        if let Some(ref active) = last_hash {
                            if purged_hashes.iter().any(|h| h == active) {
                                last_hash = None;
                            }
                        }
                        let _ = app.emit("clipboard-updated", ());
                    }
                }
            }

            std::thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_html_to_clean_plain_text() {
        let html = "<html><style>body{color:red}</style><body><h1>Title</h1><p>Hello &amp; <b>world</b></p><script>alert(1)</script></body></html>";
        assert_eq!(strip_html(html), "Title\nHello & world");
    }

    #[test]
    fn detects_common_secret_patterns() {
        assert_eq!(
            detect_secret("export AWS_KEY=AKIAIOSFODNN7EXAMPLE"),
            Some("AWS Access Key")
        );
        assert_eq!(
            detect_secret(
                "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U"
            ),
            Some("JWT Token")
        );
        assert_eq!(
            detect_secret("DATABASE_URL=postgres://user:pass@localhost:5432/app"),
            Some(".env Secret")
        );
        assert_eq!(
            detect_secret("-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----"),
            Some("Private Key")
        );
        assert_eq!(detect_secret("Regular clipboard sentence with spaces."), None);
    }

    #[test]
    fn encodes_rgba_buffer_to_valid_png() {
        let pixels = vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255];
        let png = encode_rgba_to_png(2, 2, &pixels).unwrap();
        assert!(png.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]));
    }
}
