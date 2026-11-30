use regex::Regex;
use std::sync::LazyLock;

static REDACT_QUERY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)((?:[?&]|\b)(?:info|chksum|password|data|token|challenge|csrf-token|_csrf(?:-[\w-]+)?)=)[^&\s"'<>]*"#)
        .expect("valid redact query regex")
});

static REDACT_JSON_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)("(?:info|password|chksum|data|token|challenge|csrf-token|_csrf(?:-[\w-]+)?)"\s*:\s*")((?:\\.|[^"\\])*)""#)
        .expect("valid redact json regex")
});

/// Masks credential-bearing portal fields in URLs and JSON bodies before logging/export.
pub fn redact_sensitive(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let step1 = REDACT_QUERY_RE.replace_all(input, "${1}<REDACTED>");
    REDACT_JSON_RE
        .replace_all(&step1, r#"${1}<REDACTED>""#)
        .into_owned()
}

/// reqwest errors retain credential-bearing request URLs. Strip those before
/// formatting, and classify transport causes without exposing their strings.
pub(crate) fn request_error_message(error: reqwest::Error) -> String {
    use std::error::Error;

    if error.is_timeout() {
        return "request timed out".to_string();
    }
    let mut source = error.source();
    while let Some(cause) = source {
        let message = cause.to_string().to_ascii_lowercase();
        if message.contains("198.18.") {
            return "connection to fake-IP 198.18.x.x failed".to_string();
        }
        if message.contains("connection reset") || message.contains("forcibly closed") {
            return "connection reset by peer".to_string();
        }
        source = cause.source();
    }
    redact_sensitive(&error.without_url().to_string())
}
