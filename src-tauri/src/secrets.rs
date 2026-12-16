use std::sync::OnceLock;

use regex::Regex;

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
                "GitHub Token",
                Regex::new(r"\b(?:gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,})\b")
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
                    r"\b(?:sk_(?:live|test)_[0-9A-Za-z]{24,}|xox[baprs]-[0-9A-Za-z-]{10,}|sk-(?:proj-)?[A-Za-z0-9_-]{32,})\b",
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

pub fn mask_secret(text: &str) -> String {
    let compact: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let char_count = compact.chars().count();
    if char_count <= 10 {
        return "•".repeat(char_count.max(6));
    }
    let head: String = compact.chars().take(5).collect();
    let tail: String = compact
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{head}••••••••{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_secret_patterns() {
        let aws_sample = format!("export AWS_KEY={}IOSFODNN7EXAMPLE", "AKIA");
        let jwt_sample = format!(
            "{}.{}.{}",
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9",
            "eyJzdWIiOiIxMjM0NTY3ODkwIn0",
            "dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U"
        );
        let gh_classic = format!("ghp_{}", "1234567890abcdef1234567890abcdef1234");
        let gh_pat = format!("github_{}_{}", "pat", "11AAAAAA0123456789abcdef_ABCDEF1234567890");
        let private_key = format!(
            "-----BEGIN OPENSSH {}-----\nabc\n-----END OPENSSH {}-----",
            "PRIVATE KEY", "PRIVATE KEY"
        );
        let stripe_key = format!("sk_{}_{}", "live", "51N9x8y7z6w5v4u3t2s1r0q9p8o");

        assert_eq!(detect_secret(&aws_sample), Some("AWS Access Key"));
        assert_eq!(detect_secret(&jwt_sample), Some("JWT Token"));
        assert_eq!(detect_secret(&gh_classic), Some("GitHub Token"));
        assert_eq!(detect_secret(&gh_pat), Some("GitHub Token"));
        assert_eq!(
            detect_secret("DATABASE_URL=postgres://user:pass@localhost:5432/app"),
            Some(".env Secret")
        );
        assert_eq!(detect_secret(&private_key), Some("Private Key"));
        assert_eq!(detect_secret(&stripe_key), Some("API Token"));
        assert_eq!(detect_secret("Regular clipboard sentence with spaces."), None);
    }

    #[test]
    fn masks_short_and_long_secrets() {
        let aws_sample = format!("{}IOSFODNN7EXAMPLE", "AKIA");
        assert_eq!(mask_secret("abc"), "••••••");
        assert_eq!(mask_secret(&aws_sample), "AKIAI••••••••MPLE");
    }
}
