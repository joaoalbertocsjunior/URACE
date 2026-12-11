# Sprint 163 — Network partition recovery and gossip state reconciliation

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

`urace-p2p/tests/partition_recovery.rs`: three-node setup. Node A gossips a feature; simulate partition (drop Node B and C transport); reconnect all; verify Node B and C populate `remote_asset_cache` via re-announcement from Node A. Verify no double-mint on reconnect (`seq_monotonic` check on credit ledger).

## Background

Gossip uses a replay guard with a 120 s window (`urace-p2p/src/gossip_integrity.rs`). On reconnect, a node that missed a gossip message during partition will not receive it again unless the sender re-announces. Periodic re-announce (if not implemented) must be added to `gossip_registry.rs` or `p2p_service.rs`.

Double-mint risk: if Node A re-announces and both Node B and C accept and attempt to mint, `credit_ledger.rs` deduplicates by `task_id` + HMAC chain seq — a replay of the same `task_id` must be rejected with `SeqError` or `DuplicateEntry`, not silently minted again. Sprint 160 adversarial tests cover the seq check; this test covers the gossip-triggered path specifically.

## Changes required

### `core/crates/urace-p2p/src/gossip_registry.rs`

Verify or add `periodic_reannounce()` — called on reconnect, re-gossips entries younger than their TTL to newly connected peers. Configure interval (default: 60 s).

### `core/crates/urace-p2p/src/p2p_service.rs`

On peer reconnect event, call `gossip_registry.periodic_reannounce(peer_id)` to push state to the reconnected peer.

### `core/crates/urace-p2p/tests/partition_recovery.rs` (new)

```rust
#[tokio::test]
async fn partition_then_reconnect_populates_remote_cache() {
    let (node_a, node_b, node_c) = build_three_node_mesh().await;
    node_a.gossip_feature("feat-1", "code-gen").await;
    // partition
    node_b.drop_transport(); node_c.drop_transport();
    // reconnect
    node_b.reconnect(&node_a).await; node_c.reconnect(&node_a).await;
    // assert
    assert!(node_b.remote_asset_cache.contains_key("code-gen"));
    assert!(node_c.remote_asset_cache.contains_key("code-gen"));
    // no double-mint
    assert_no_seq_gap(&node_b.credit_ledger);
    assert_no_seq_gap(&node_c.credit_ledger);
}
```

## Acceptance criteria

```sh
cargo test -p urace-p2p --test partition_recovery
cargo test --workspace
```

Test passes: `remote_asset_cache` populated on Node B and C post-reconnect; credit ledger seq monotonic, no duplicate entries.

## What this closes

Network partition recovery has never been tested. A five-node mesh that loses a node or a network segment has no guaranteed convergence path in the current implementation. Gossip TTL eviction (Sprint 162) removes stale entries — but convergence after a partition requires the DHT's `find_node` refresh cycle to re-route around the missing segment. This sprint proves convergence happens within a bounded time window.

## Dependencies

Sprints 121–127 (P2P multi-node), Sprint 160 (seq_monotonic adversarial test baseline)
