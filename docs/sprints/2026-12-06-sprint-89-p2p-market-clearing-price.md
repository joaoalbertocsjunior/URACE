# Sprint 89 — P2P market clearing price: competitive bid selection

**Date:** 2026-12-06
**Status:** Planned

## Goal

When multiple peers respond with bids, the router selects the cheapest bid that is below the direct-call baseline. If no bid is cheaper, the task falls back to local execution. The selection is logged with all received bids for observability.

## Background

`PeerTaskRouter::route_task` in `peer_task_router.rs:104` collects bids within `RPC_TIMEOUT_SECS`. The bid selection logic after the timeout needs to be verified.

`route_with_cost_check` (Sprint 74) wraps `route_task` and compares `winning_bid.bid_usd < direct_usd`. But the multi-bid scenario — where 3 peers respond with different prices — needs to be tested.

The `TaskBid` type has `bid_usd: f64`. Sorting is by ascending `bid_usd`.

## Gap

1. No test with 3 competing peers at different prices.
2. No observability: when multiple bids arrive, only the winner is logged, not the full competitive landscape.
3. No `RuntimeEvent::BidReceived` variant that lists all bids.
4. `route_with_cost_check` falls back to `ExecuteLocally` when the winning bid equals the direct cost — no epsilon check.

## Changes required

### `core/crates/urace/src/runtime_loop/runtime_event.rs`

Add variant:
```rust
BidReceived {
    task_id: String,
    bids: Vec<(String, f64)>, // (peer_id, bid_usd)
    winner_peer_id: Option<String>,
    direct_cost_usd: f64,
},
```

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

After routing decision:
```rust
let _ = ctx.event_bcast.send(RuntimeEvent::BidReceived {
    task_id: task.task_id.clone(),
    bids: vec![(peer.peer_id.clone(), peer.bid_usd)],
    winner_peer_id: Some(peer.peer_id.clone()),
    direct_cost_usd: direct_usd,
});
```

For multi-bid visibility, store all bids in routing decision (extend `RoutingDecision::Borrow` to include `all_bids: Vec<TaskBid>`).

### `core/crates/urace-p2p/src/peer_task_router.rs`

In bid selection, log all received bids at DEBUG level:
```rust
debug!(task_id = %task_id, bid_count = bids.len(), winning_bid = bids[0].bid_usd, "bid market cleared");
```

Add epsilon: use bid only if `bid_usd < direct_usd * 0.99` (must be at least 1% cheaper).

### `core/crates/urace-p2p/tests/market_clearing.rs` (new)

```
1. Create PeerTaskRouter.
2. Inject 3 synthetic bids: peer-A=0.009, peer-B=0.007, peer-C=0.008 (direct cost = 0.01).
3. Call route_with_cost_check.
4. Assert winner is peer-B (cheapest).
5. With all bids >= 0.01: assert ExecuteLocally.
```

## Acceptance criteria

```sh
cargo test -p urace-p2p -- market_clearing_selects_cheapest
cargo test -p urace-p2p -- market_clearing_fallback_local
cargo test  # workspace green
```

## Dependencies

Sprint 74 (bid protocol), Sprint 81 (sell side pricing)
