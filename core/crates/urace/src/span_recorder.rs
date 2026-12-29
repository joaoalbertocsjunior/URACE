//! Local span recorder — appends OTel-style span records to `state/traces.jsonl`
//! for offline inspection without a live OTLP collector.
//!
//! When an OTLP collector is configured, spans go there. This recorder provides
//! a parallel lightweight path for local `urace traces` inspection.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One recorded span.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpanRecord {
    /// OTel trace ID (hex). Two spans with the same trace_id belong to one trace.
    pub trace_id: String,
    /// OTel span ID (hex).
    pub span_id: String,
    /// Parent span ID (None = root span).
    pub parent_span_id: Option<String>,
    /// Span name (operation or component label).
    pub name: String,
    /// Domain tag: `lifecycle`, `p2p`, `settlement`, `authority`.
    pub domain: String,
    /// Start timestamp (Unix ms).
    pub start_ms: u64,
    /// End timestamp (Unix ms). None if span is still open.
    pub end_ms: Option<u64>,
    /// Arbitrary key/value attributes.
    pub attributes: std::collections::HashMap<String, String>,
    /// Error message if the span represents a failed operation.
    pub error: Option<String>,
}

/// Write-only handle to the local trace store.
pub struct SpanStore {
    path: PathBuf,
}

impl SpanStore {
    pub fn open(state_dir: &Path) -> Self {
        SpanStore {
            path: state_dir.join("traces.jsonl"),
        }
    }

    /// Append a completed span record.
    pub fn record(&self, span: &SpanRecord) -> std::io::Result<()> {
        use std::io::Write;
        let line = serde_json::to_string(span)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        writeln!(f, "{line}")
    }

    /// Read all recorded spans (best-effort; ignores malformed lines).
    pub fn entries(&self) -> Vec<SpanRecord> {
        let raw = match std::fs::read_to_string(&self.path) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        raw.lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }
}

/// Convenience: emit a completed lifecycle span with no children.
pub fn record_lifecycle_span(
    store: &SpanStore,
    name: &str,
    trace_id: &str,
    attributes: std::collections::HashMap<String, String>,
    error: Option<String>,
) {
    let now = now_ms();
    let span = SpanRecord {
        trace_id: trace_id.to_owned(),
        span_id: short_id(),
        parent_span_id: None,
        name: name.to_owned(),
        domain: "lifecycle".to_owned(),
        start_ms: now,
        end_ms: Some(now),
        attributes,
        error,
    };
    let _ = store.record(&span);
}

/// Convenience: emit a completed P2P span.
pub fn record_p2p_span(
    store: &SpanStore,
    name: &str,
    trace_id: &str,
    attributes: std::collections::HashMap<String, String>,
    error: Option<String>,
) {
    let now = now_ms();
    let span = SpanRecord {
        trace_id: trace_id.to_owned(),
        span_id: short_id(),
        parent_span_id: None,
        name: name.to_owned(),
        domain: "p2p".to_owned(),
        start_ms: now,
        end_ms: Some(now),
        attributes,
        error,
    };
    let _ = store.record(&span);
}

/// Convenience: emit a completed settlement span.
pub fn record_settlement_span(
    store: &SpanStore,
    name: &str,
    trace_id: &str,
    attributes: std::collections::HashMap<String, String>,
    error: Option<String>,
) {
    let now = now_ms();
    let span = SpanRecord {
        trace_id: trace_id.to_owned(),
        span_id: short_id(),
        parent_span_id: None,
        name: name.to_owned(),
        domain: "settlement".to_owned(),
        start_ms: now,
        end_ms: Some(now),
        attributes,
        error,
    };
    let _ = store.record(&span);
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn short_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    format!("{:08x}", nanos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_and_read_lifecycle_span() {
        let dir = tempfile::tempdir().unwrap();
        let store = SpanStore::open(dir.path());
        let mut attrs = std::collections::HashMap::new();
        attrs.insert("goal_id".to_string(), "g1".to_string());
        record_lifecycle_span(&store, "goal_created", "trace-1", attrs, None);
        let entries = store.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].domain, "lifecycle");
        assert_eq!(entries[0].name, "goal_created");
    }

    #[test]
    fn record_and_read_p2p_span() {
        let dir = tempfile::tempdir().unwrap();
        let store = SpanStore::open(dir.path());
        record_p2p_span(&store, "dht_lookup", "trace-2", Default::default(), None);
        let entries = store.entries();
        assert_eq!(entries[0].domain, "p2p");
    }

    #[test]
    fn record_and_read_settlement_span() {
        let dir = tempfile::tempdir().unwrap();
        let store = SpanStore::open(dir.path());
        record_settlement_span(
            &store,
            "evm_submit",
            "trace-3",
            Default::default(),
            Some("gas_too_low".to_string()),
        );
        let entries = store.entries();
        assert_eq!(entries[0].domain, "settlement");
        assert_eq!(entries[0].error, Some("gas_too_low".to_string()));
    }
}
