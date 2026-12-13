//! Canonical timestamp helpers for consistent Unix-seconds timestamps across URACE.
//!
//! All state files must use `now_unix_secs()` — never `SystemTime` directly.

/// Returns current Unix timestamp in seconds.
pub fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Returns current Unix timestamp in milliseconds.
pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
