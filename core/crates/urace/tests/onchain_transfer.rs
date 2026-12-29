//! Sprint 207 — On-chain Transfer event listener + reputation boost.

use urace_ledger::ReputationStore;

fn open_store() -> (ReputationStore, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let store = ReputationStore::open(dir.path().join("rep.jsonl"), [0u8; 32]).unwrap();
    (store, dir)
}

/// A confirmed on-chain transfer boosts the peer's reputation score.
#[test]
fn onchain_transfer_boosts_reputation() {
    let (store, _dir) = open_store();
    let peer = "peer-with-onchain-transfer";

    let before = store.score(peer).unwrap_or(0.0);
    store
        .update_reputation_from_onchain_transfer(peer, 5_000_000)
        .expect("reputation update must succeed");
    let after = store.score(peer).unwrap_or(0.0);

    assert!(
        after > before,
        "reputation must increase after on-chain transfer"
    );
    // 5_000_000 / 1_000_000 = 5.0 boost; capped at 10.0
    assert!(
        (after - before - 5.0).abs() < 0.01,
        "boost should be ~5.0 for 5M UCR"
    );
}

/// Large transfers are capped at 10.0 boost.
#[test]
fn onchain_transfer_boost_is_capped() {
    let (store, _dir) = open_store();
    let peer = "whale-peer";

    store
        .update_reputation_from_onchain_transfer(peer, 1_000_000_000)
        .expect("reputation update must succeed");
    let score = store.score(peer).unwrap_or(0.0);
    assert!(
        score <= 10.0 + f64::EPSILON,
        "boost must be capped at 10.0; got {score}"
    );
}

/// When no RPC is configured, `poll_transfer_events` returns empty without error.
#[test]
fn poll_transfer_events_no_rpc_returns_empty() {
    use urace_settlement::evm::{EvmConfig, EvmSettlementAdapter};

    let cfg = EvmConfig {
        rpc_url: None,
        chain_id: 80002,
        contract_address: Some("0xAAAABBBBCCCCDDDDEEEEFFFF0000111122223333".into()),
        token_settlement: true,
        default_gas_price_gwei: 30,
        default_gas_limit: 300_000,
    };
    let adapter = EvmSettlementAdapter::new(cfg);
    let events = adapter
        .poll_transfer_events(0)
        .expect("must not error without RPC");
    assert!(events.is_empty(), "must return empty vec without RPC");
}
