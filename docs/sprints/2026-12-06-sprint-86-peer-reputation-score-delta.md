# Sprint 86 — Peer reputation score delta from borrow outcomes

**Date:** 2026-12-06
**Status:** Planned

## Goal

After each borrow, the borrower Node A records a quality score for the lending peer Node B in `ImprovementLoop`. A peer's reputation (average quality score over the last N borrows) influences routing priority: higher-reputation peers are preferred when bid prices are equal.

## Background

`ImprovementLoop` in `core/crates/urace-p2p/src/peer_improvement.rs` has `record(peer_id, task_id, quality_score, at, evidence)` and `peer_quality_score(peer_id) -> f64`.

`PeerImprovementRecord` (line 29) holds `peer_id`, `task_id`, `quality_score: f64 in [0.0, 1.0]`, `at`, `evidence`.

The quality score for a P2P borrow is computed in `work_dispatch.rs:502` as `p2p_quality_score`. This value is not passed to any `ImprovementLoop`.

`PeerTaskRouter` has no reference to `ImprovementLoop`. When two peers bid at the same price, the router currently picks the first one in the candidates list (lexicographic order or insertion order).

## Gap

1. `p2p_quality_score` from dispatch is never stored in `ImprovementLoop`.
2. `PeerTaskRouter::route_task` does not sort candidates by reputation.
3. No `ImprovementLoop` reference in `LoopContext`.
4. No CLI command to inspect peer reputation scores.

## Changes required

### `core/crates/urace/src/runtime_loop/mod.rs` — `LoopContext`

Add field:
```rust
pub peer_improvement: Arc<parking_lot::Mutex<ImprovementLoop>>,
```
Wire in `LoopContext::new`.

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

After computing `p2p_quality_score` and completing the P2P borrow (line 502+):
```rust
{
    let mut improvement = ctx.peer_improvement.lock();
    let record = PeerImprovementRecord {
        peer_id: peer.peer_id.clone(),
        task_id: task.task_id.clone(),
        quality_score: p2p_quality_score,
        at: utc_now(),
        evidence: remote_result.output.clone(),
    };
    if let Err(e) = improvement.record_validated(record) {
        warn!(error = %e, "peer improvement record failed");
    }
}
```

### `core/crates/urace-p2p/src/peer_task_router.rs`

Add `improvement_loop: Option<Arc<parking_lot::Mutex<ImprovementLoop>>>` to `PeerTaskRouter`.

After collecting bids, sort by `bid_usd` then by `improvement_loop.peer_quality_score(peer_id)` descending:
```rust
bids.sort_by(|a, b| {
    a.bid_usd.partial_cmp(&b.bid_usd).unwrap_or(std::cmp::Ordering::Equal)
        .then_with(|| {
            let qa = reputation(&a.peer_id);
            let qb = reputation(&b.peer_id);
            qb.partial_cmp(&qa).unwrap_or(std::cmp::Ordering::Equal)
        })
});
```

### `core/crates/urace/src/main.rs` — `handle_network`

Add `NetworkCommands::Reputation`:
```
urace network reputation
```
Reads `peer_improvement` state (from a JSON snapshot file) and prints top 10 peers by average quality.

## Acceptance criteria

```sh
cargo test -p urace -- peer_reputation_recorded_after_borrow
cargo test -p urace-p2p -- routing_prefers_higher_reputation_peer
cargo test  # workspace green
```

## Dependencies

Sprint 77 (two-node integration), Sprint 80 (network CLI)
