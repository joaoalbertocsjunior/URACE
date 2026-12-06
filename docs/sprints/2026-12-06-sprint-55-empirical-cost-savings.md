# Sprint 55 — Empirical cost savings validation

**Date:** 2026-12-06  
**Branch:** main

## Goal

Replace the formula-based savings assertion in CI with one that runs against two real
UDP-connected P2P nodes and measures actual bid competition. The 50% savings claim
becomes empirically testable, not theoretical.

## Root cause

`urace-benchmarking/src/cost_savings.rs` computes savings from fixed assumptions
(60% first-call cache hit, 75% reuse cache hit). The CI floor check (`≥30%`) runs on
mock data only. The E2E P2P test (`p2p_two_node.rs`) uses pre-seeded synthetic bids
and in-process routing — no real market clearing has ever been measured.

## Phases

### Phase A — Routing metrics in cost_tracker.rs

Add fields to `CostTotals`:

```rust
pub p2p_tasks_routed: u64,
pub p2p_tasks_local: u64,
pub p2p_total_saving_usd: f64,
```

`record_p2p_routing_decision(local_cost: f64, winning_bid: f64)` — appends a record,
accumulates `p2p_total_saving_usd = local_cost - winning_bid`.

### Phase B — Wire into work_dispatch.rs

After P2P routing decision in `work_dispatch.rs`: call
`cost_tracker.record_p2p_routing_decision(local_estimate, peer_bid)` when a P2P bid
wins. Increment `p2p_tasks_local` when falling back to local executor.

### Phase C — Real two-node UDP benchmark test

Add `urace-benchmarking/tests/real_p2p_savings.rs` (feature-gated `real_p2p_test`):

1. Bind two `P2PService` instances on `127.0.0.1:0` (real UDP sockets).
2. Bootstrap B to A.
3. Submit 10 tasks; B bids 50% of local cost baseline.
4. Assert: `p2p_total_saving_usd / (10 * local_baseline) >= 0.30`.
5. Assert: all 10 tasks were routed to B (not executed locally).

CI flag: `cargo test -p urace-benchmarking --features real_p2p_test -- real_p2p_savings`

## Falsifiable success criterion

```sh
cargo test -p urace-benchmarking --features real_p2p_test -- real_p2p_savings
# passes: ≥30% savings measured over real UDP routing

urace run --cycles 20 --network.enabled
urace settle status
# shows p2p_tasks_routed, savings_usd_total
```

## Status

- [ ] Phase A: routing metrics in CostTotals
- [ ] Phase B: wire in work_dispatch.rs
- [ ] Phase C: real two-node UDP benchmark test
- [ ] CI flag added to Cargo.toml features
- [ ] `cargo test` clean
