//! Cycle 39 — SPIFFE/SPIRE + immudb + OpenBao adapter tests (Sprints 270–272).

use urace_adapters::immudb::ImmudbAdapter;
use urace_adapters::openbao::OpenBaoAdapter;
use urace_adapters::spiffe::SpiffeAdapter;

// ── SpiffeAdapter ─────────────────────────────────────────────────────────────

#[test]
fn spiffe_stub_when_no_socket() {
    let adapter = SpiffeAdapter::new(None);
    assert!(adapter.is_stub());
}

#[test]
fn spiffe_fetch_svid_returns_spiffe_uri() {
    let adapter = SpiffeAdapter::new(None);
    let svid = adapter.fetch_svid("peer-abc");
    assert_eq!(svid.spiffe_id, "spiffe://urace.dev/peer/peer-abc");
    assert!(!svid.is_expired());
}

#[test]
fn spiffe_svid_valid_for_one_hour() {
    let adapter = SpiffeAdapter::new(None);
    let svid = adapter.fetch_svid("peer-xyz");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    assert!(svid.valid_until_secs > now + 3500);
}

// ── ImmudbAdapter ─────────────────────────────────────────────────────────────

#[test]
fn immudb_stub_when_no_endpoint() {
    let adapter = ImmudbAdapter::new(None);
    assert!(adapter.is_stub());
}

#[test]
fn immudb_set_returns_entry_with_key_value() {
    let adapter = ImmudbAdapter::new(None);
    let entry = adapter.set("my-key", "my-value");
    assert_eq!(entry.key, "my-key");
    assert_eq!(entry.value, "my-value");
}

#[test]
fn immudb_stub_set_has_zero_tx_id() {
    let adapter = ImmudbAdapter::new(None);
    let entry = adapter.set("k", "v");
    assert_eq!(entry.tx_id, 0);
}

// ── OpenBaoAdapter ────────────────────────────────────────────────────────────

#[test]
fn openbao_not_configured_without_env() {
    // Ensure env vars are absent for this test.
    std::env::remove_var("OPENBAO_ADDR");
    std::env::remove_var("OPENBAO_TOKEN");
    let adapter = OpenBaoAdapter::from_env();
    assert!(!adapter.is_configured());
}

#[test]
fn openbao_read_secret_returns_none_without_endpoint() {
    let adapter = OpenBaoAdapter::new(None, None);
    assert!(adapter.read_secret("secret/data/test").is_none());
}

#[test]
fn openbao_read_secret_returns_some_with_endpoint() {
    let adapter = OpenBaoAdapter::new(
        Some("http://localhost:8200".into()),
        Some("root-token".into()),
    );
    assert!(adapter.is_configured());
    let secret = adapter.read_secret("secret/data/api-key");
    assert!(secret.is_some());
}
