use std::io::{ErrorKind, Write};
use std::process::{Command, Stdio};

pub fn is_tesseract_available() -> bool {
    Command::new("tesseract")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn extract_text_from_png(png_bytes: &[u8]) -> Result<String, String> {
    let mut child = Command::new("tesseract")
        .args(["stdin", "stdout", "--psm", "6"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| {
            if err.kind() == ErrorKind::NotFound {
                "Tesseract OCR binary not found in PATH. Install tesseract-ocr to enable image OCR."
                    .to_string()
            } else {
                format!("Failed to launch tesseract: {err}")
            }
        })?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(png_bytes)
            .map_err(|e| format!("Failed to stream image to tesseract: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for tesseract: {e}"))?;

    if !output.status.success() {
        let err_msg = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err_msg.is_empty() {
            format!("Tesseract exited with status {}", output.status)
        } else {
            err_msg
        });
    }

    let text = normalize_ocr_output(&String::from_utf8_lossy(&output.stdout));
    if text.is_empty() {
        return Err("No readable text detected in image.".to_string());
    }
    Ok(text)
}

pub fn normalize_ocr_output(raw: &str) -> String {
    raw.replace("\r\n", "\n")
        .replace('\r', "\n")
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::normalize_ocr_output;

    #[test]
    fn normalizes_line_endings_and_trims_outer_whitespace() {
        let input = "\r\n  Hello World   \r\nLine two\t \r\n\n";
        assert_eq!(normalize_ocr_output(input), "Hello World\nLine two");
    }

    #[test]
    fn collapses_whitespace_only_output_to_empty() {
        assert_eq!(normalize_ocr_output("  \r\n\t\n "), "");
    }
}
