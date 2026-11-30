use std::collections::VecDeque;
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde::Serialize;

const MAX_MESSAGE_BYTES: usize = 4096;
const MAX_ENTRIES: usize = 2000;

#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    /// Milliseconds since the Unix epoch, suitable for JavaScript Date.
    pub time: u64,
    pub kind: String,
    pub message: String,
}

/// In-memory only. The owner supplies synchronization with its application state.
/// Entry count and message size are independently bounded.
pub struct LogBuffer {
    entries: VecDeque<LogEntry>,
    capacity: usize,
}

impl Default for LogBuffer {
    fn default() -> Self { Self::new(300) }
}

impl LogBuffer {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.min(MAX_ENTRIES);
        Self { entries: VecDeque::with_capacity(capacity), capacity }
    }

    pub fn push(&mut self, kind: &str, message: &str) {
        if self.capacity == 0 { return; }
        let time = SystemTime::now().duration_since(UNIX_EPOCH)
            .unwrap_or_default().as_millis().min(u64::MAX as u128) as u64;
        let kind = match kind {
            "debug" | "info" | "success" | "warning" | "error" | "auth" | "keepalive" | "status" => kind,
            "warn" => "warning",
            _ => "info",
        };
        let mut message = redact(message);
        if message.len() > MAX_MESSAGE_BYTES {
            let mut end = MAX_MESSAGE_BYTES;
            while !message.is_char_boundary(end) { end -= 1; }
            message.truncate(end);
        }
        if self.entries.len() == self.capacity { self.entries.pop_front(); }
        self.entries.push_back(LogEntry { time, kind: kind.into(), message });
    }

    pub fn snapshot(&self) -> Vec<LogEntry> {
        self.entries.iter().cloned().collect()
    }

    pub fn clear(&mut self) { self.entries.clear(); }
}

// Match whole quoted values, including JSON escaped quotes, before generic
// key/value forms. Never leave the suffix of an escaped credential behind.
static JSON_SECRETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r#"(?i)("(?:password|passwd|pwd|token|access_token|refresh_token|id_token|authorization|cookie|set-cookie|secret|client_secret|info|chksum|challenge|username|session_id|data|csrf-token|_csrf(?:-[\w-]+)?)"\s*:\s*)"(?:\\.|[^"\\])*""#
).expect("valid JSON secret pattern"));
static HEADERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"(?im)\b(authorization|proxy-authorization|cookie|set-cookie)\s*:\s*[^\r\n]*"
).expect("valid header secret pattern"));
static ASSIGNMENTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r#"(?i)\b(password|passwd|pwd|token|access_token|refresh_token|id_token|secret|client_secret|info|chksum|challenge|username|session_id|data|csrf-token|_csrf(?:-[\w-]+)?)(\s*[=:]\s*)(?:"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[^\s&,;\}\]]+)"#
).expect("valid assignment secret pattern"));
static URL_CREDENTIALS: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"(?i)(https?://)[^\s/@]+(?::[^\s/@]*)?@"
).expect("valid URL credentials pattern"));
static ENCODED_ASSIGNMENTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"(?i)\b(password|passwd|pwd|token|access_token|refresh_token|secret|info|chksum|username|data|csrf-token|_csrf(?:-[\w-]+)?)%3d[^\s&]*"
).expect("valid encoded assignment pattern"));

/// Redacts structured protocol secrets, query strings, headers, and URL userinfo.
/// Do not log arbitrary credential strings. When an upstream error may echo a
/// known password without a label, call `redact_with_secrets` first.
pub fn redact(message: &str) -> String {
    let json = JSON_SECRETS.replace_all(message, "${1}\"[redacted]\"");
    let headers = HEADERS.replace_all(&json, "${1}: [redacted]");
    let assignments = ASSIGNMENTS.replace_all(&headers, "${1}${2}[redacted]");
    let encoded = ENCODED_ASSIGNMENTS.replace_all(&assignments, "${1}%3D[redacted]");
    let urls = URL_CREDENTIALS.replace_all(&encoded, "${1}[redacted]@");
    urls.chars().filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t')).collect()
}

pub fn redact_with_secrets(message: &str, secrets: &[&str]) -> String {
    let mut result = message.to_owned();
    // Longest secrets first prevents one secret from exposing a suffix of another.
    let mut secrets: Vec<_> = secrets.iter().copied().filter(|s| !s.is_empty()).collect();
    secrets.sort_unstable_by_key(|secret| std::cmp::Reverse(secret.len()));
    for secret in secrets { result = result.replace(secret, "[redacted]"); }
    redact(&result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_urls_headers_and_escaped_json() {
        for (input, secrets) in [
            ("https://alice:secret@host/?password=hunter2&info=encoded&chksum=digest", vec!["alice", "secret", "hunter2", "encoded", "digest"]),
            ("Authorization: Bearer sensitive-token\nCookie: sid=cookie-value", vec!["sensitive-token", "cookie-value"]),
            (r#"{"password":"start\"middle\\end","username":"alice"}"#, vec!["start", "middle", "end", "alice"]),
            ("password='secret with spaces' token=abc", vec!["secret", "spaces", "abc"]),
            ("password%3Dencoded-secret%26username%3Dalice", vec!["encoded-secret", "alice"]),
        ] {
            let output = redact(input);
            for secret in secrets { assert!(!output.contains(secret), "{output}"); }
        }
    }

    #[test]
    fn ring_is_bounded_and_unicode_truncation_is_safe() {
        let mut logs = LogBuffer::new(2);
        logs.push("info", "old");
        logs.push("warning", "retained");
        logs.push("error", &"网".repeat(3000));
        let entries = logs.snapshot();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].message, "retained");
        assert!(entries[1].message.len() <= MAX_MESSAGE_BYTES);
        assert!(entries[1].message.chars().all(|ch| ch == '网'));
        let mut disabled = LogBuffer::new(0);
        disabled.push("info", "not retained");
        assert!(disabled.snapshot().is_empty());
    }

    #[test]
    fn known_unlabelled_secrets_are_removed_longest_first() {
        let output = redact_with_secrets("failed abcdef and abc", &["abc", "abcdef", ""]);
        assert!(!output.contains("abc"));
        assert!(!output.contains("def"));
    }

    #[test]
    fn redacts_sso_data_csrf_and_preserves_domain_categories() {
        let redacted = redact("GET /site/sso?data=emgtQ046dXNlcjoxMjM4&_csrf-8800=tok123");
        assert!(!redacted.contains("emgtQ046dXNlcjoxMjM4"));
        assert!(!redacted.contains("tok123"));

        let mut logs = LogBuffer::new(8);
        logs.push("auth", "connected");
        logs.push("keepalive", "online");
        logs.push("status", "offline");
        let kinds: Vec<_> = logs.snapshot().into_iter().map(|e| e.kind).collect();
        assert_eq!(kinds, vec!["auth", "keepalive", "status"]);
        logs.clear();
        assert!(logs.snapshot().is_empty());
        logs.push("info", "fresh");
        assert_eq!(logs.snapshot().len(), 1);
    }
}
