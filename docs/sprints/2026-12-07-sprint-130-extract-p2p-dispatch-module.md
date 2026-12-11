# Sprint 130 — Extract P2P dispatch paths from `work_dispatch.rs`

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Extract the P2P-specific work dispatch logic (Step 0b remote gossip-cache lookup and P2P bid routing) from `work_dispatch.rs` into a focused `p2p_dispatch.rs` module, reducing `work_dispatch.rs` from 1,280 to ~900 lines.

## Background

`work_dispatch.rs` (1,280 lines) mixes two concerns: local executor dispatch and P2P peer routing. The P2P blocks are lines 280–309 (Step 0b gossip-cache lookup, wired in Sprint 107) and lines 311–430+ (P2P bid routing via `PeerTaskRouter`). The sibling module `runtime_loop/p2p_routing.rs` (180 lines) already holds peer selection utilities. The new `p2p_dispatch.rs` will be a sibling that exposes two `pub(super)` async functions called from `work_dispatch.rs`.

## Changes required

### `runtime_loop/p2p_dispatch.rs` (new file)

Extract into two functions:

`pub(super) async fn try_remote_cache_hit(ctx, task, capability, direct_usd) -> Option<()>` — acquires `ctx.p2p_service` via `try_lock()`, checks `remote_asset_cache`, records `SavingsStack::cache_hit()`, emits `RuntimeEvent::CacheHit`, calls `advance_goal_from_task`, returns `Some(())` on hit.

`pub(super) async fn try_p2p_route(ctx, task, capability, input_tokens, direct_usd) -> Option<()>` — acquires P2P service lock, calls `router.route_with_cost_check()`, handles `RoutingDecision::Borrow { peer }` and `RoutingDecision::Local`, returns `Some(())` if routed to peer.

### `runtime_loop/mod.rs`

Add `mod p2p_dispatch;`.

### `work_dispatch.rs`

Replace inlined Step 0b and P2P routing blocks with:
```rust
if p2p_dispatch::try_remote_cache_hit(ctx, &task, &capability, direct_usd).await.is_some() { continue; }
if p2p_dispatch::try_p2p_route(ctx, &task, &capability, input_tokens, direct_usd).await.is_some() { continue; }
```

## Acceptance criteria

```sh
wc -l core/crates/urace/src/runtime_loop/work_dispatch.rs  # expect ≤ 900
cargo test -p urace -- remote_asset_cache_lookup_skips_executor
cargo test --workspace
cargo clippy --workspace
```

## Why this is not a rabbit hole

P2P dispatch logic embedded in `work_dispatch.rs` intermixes routing decisions with execution decisions, making both harder to reason about. Cycles 11–12 will modify the gossip-cache lookup and bid routing paths. This extraction isolates those paths before they are modified, reducing the risk that future edits accidentally break local dispatch behavior.

## Dependencies

Requires `urace_work::WorkTask` and `urace_p2p::peer_task_router::RoutingDecision` to be public (already are). No behavior changes.
