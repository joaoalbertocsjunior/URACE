# Sprint 162 — 24h multi-node stability test (5 nodes, memory and handle audit)

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

`urace/tests/stability/multinode_24h.rs` starts 5 in-process URACE nodes connected via loopback and runs a time-compressed equivalent of 24 h of events (via mock clock). Checks every 1,000 cycles: memory growth, open file handle count, DHT table size, and HMAC chain integrity.

## Background

`urace/tests/stability_1000_cycles.rs` runs a single node. It passes (Tier 3 CI gate, Sprint 114). Five-node mesh tests P2P gossip stability, reconnect cycles, and DHT growth under sustained load — the scenarios not covered by single-node sequential testing.

`urace-p2p/src/gossip_registry.rs` maintains gossip state. Without TTL eviction, repeated gossip announcements from 5 nodes grow the registry unboundedly. This test forces that growth to be observable and bounded.

The mock clock approach: replace `tokio::time::sleep` calls with a `MockClock` that advances on demand, allowing 24 h of simulated time to pass in ~10 minutes of wall clock.

## Changes required

### `core/crates/urace-p2p/src/gossip_registry.rs`

Verify TTL eviction is implemented for gossip entries. If absent, add `evict_expired()` called each cycle. Gossip TTL = replay guard window (120 s) + configurable buffer.

### `core/crates/urace/tests/stability/multinode_24h.rs` (new)

```rust
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore]
async fn multinode_24h_stability() {
    let nodes: Vec<_> = (0..5).map(|i| build_test_node(i)).collect();
    connect_mesh(&nodes).await;

    for checkpoint in 0..24 {  // 24 checkpoints × 1000 simulated cycles each
        run_n_cycles_all_nodes(&nodes, 1000).await;
        for node in &nodes {
            assert_memory_growth_under_mb(node, 10);
            assert_handle_count_stable(node);
            assert_dht_table_bounded(node, 10_000);
            assert_hmac_chain_integrity(node);
        }
        advance_mock_clock(Duration::from_secs(3600)).await;
    }
}
```

## Acceptance criteria

```sh
cargo test -p urace --test multinode_24h -- --ignored
```

All checkpoints pass: no memory/handle growth beyond thresholds, DHT table bounded, HMAC chain intact across all 5 nodes.

## What this closes

`stability_1000_cycles` tests a single node. Five-node mesh tests P2P gossip stability, reconnect cycles, and DHT growth under sustained load — the scenarios not covered by single-node sequential testing. `gossip_registry.rs` without TTL eviction grows unboundedly under repeated announcements from 5 nodes. This test forces that growth to be observable and bounded. It is the final stability proof before production readiness.

## Dependencies

Sprints 121–127 (P2P multi-node setup), Sprints 128–132 (refactored loop), Sprint 162 is Tier 3 / `--ignored`
