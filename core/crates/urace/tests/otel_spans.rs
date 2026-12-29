//! Integration tests for the OTel-style span recorder (Cycle 31 — Sprint 242–245).

use tempfile::tempdir;
use urace::span_recorder::{
    record_lifecycle_span, record_p2p_span, record_settlement_span, SpanStore,
};

// ── SpanStore empty ───────────────────────────────────────────────────────────

#[test]
fn span_store_empty_returns_empty() {
    let dir = tempdir().unwrap();
    let store = SpanStore::open(dir.path());
    assert!(
        store.entries().is_empty(),
        "empty store must return no entries"
    );
}

// ── lifecycle span ────────────────────────────────────────────────────────────

#[test]
fn record_and_read_lifecycle_span() {
    let dir = tempdir().unwrap();
    let store = SpanStore::open(dir.path());
    let mut attrs = std::collections::HashMap::new();
    attrs.insert("goal_id".to_string(), "g-lc-1".to_string());
    record_lifecycle_span(&store, "goal_created", "trace-lc-1", attrs, None);
    let entries = store.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].domain, "lifecycle");
    assert_eq!(entries[0].name, "goal_created");
    assert!(entries[0].error.is_none());
}

// ── p2p span ──────────────────────────────────────────────────────────────────

#[test]
fn record_and_read_p2p_span() {
    let dir = tempdir().unwrap();
    let store = SpanStore::open(dir.path());
    record_p2p_span(
        &store,
        "dht_lookup",
        "trace-p2p-1",
        Default::default(),
        None,
    );
    let entries = store.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].domain, "p2p");
    assert_eq!(entries[0].name, "dht_lookup");
}

// ── settlement span with error ────────────────────────────────────────────────

#[test]
fn record_and_read_settlement_span() {
    let dir = tempdir().unwrap();
    let store = SpanStore::open(dir.path());
    record_settlement_span(
        &store,
        "evm_submit",
        "trace-settle-1",
        Default::default(),
        Some("gas_too_low".to_string()),
    );
    let entries = store.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].domain, "settlement");
    assert_eq!(entries[0].error, Some("gas_too_low".to_string()));
}

// ── traces CLI — empty dir ────────────────────────────────────────────────────

#[tokio::test]
async fn traces_cli_no_panic_empty() {
    let dir = tempdir().unwrap();
    // create state/ so handle_traces can open SpanStore without I/O error
    std::fs::create_dir_all(dir.path().join("state")).unwrap();
    urace::cli_metrics::handle_traces(dir.path(), None, 20, false)
        .await
        .expect("handle_traces must not panic on empty store");
}

// ── traces CLI — domain filter ────────────────────────────────────────────────

#[tokio::test]
async fn traces_cli_domain_filter() {
    let dir = tempdir().unwrap();
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    let store = SpanStore::open(&state_dir);

    // Write one lifecycle and one p2p span.
    record_lifecycle_span(&store, "boot", "trace-df-1", Default::default(), None);
    record_p2p_span(
        &store,
        "peer_connect",
        "trace-df-2",
        Default::default(),
        None,
    );

    // Filter to p2p only — must not panic.
    urace::cli_metrics::handle_traces(dir.path(), Some("p2p"), 20, false)
        .await
        .expect("handle_traces with domain filter must not panic");

    // Also works in JSON mode.
    urace::cli_metrics::handle_traces(dir.path(), Some("p2p"), 20, true)
        .await
        .expect("handle_traces json mode must not panic");
}
