# Sprint 81 — Work market RPC sell side: Node B accepts and prices tasks

**Date:** 2026-12-06
**Status:** Planned

## Goal

Node B exposes a sell-side RPC that: (1) receives task execution requests, (2) prices them using its local `DirectCallBaseline` at a configurable discount, (3) executes them, and (4) returns results. The price is deterministic (based on the compiled pricing table, not caller-supplied).

## Background

`work_market_rpc.rs` in `core/crates/urace-work/src/work_market_rpc.rs` exists (from glob). Its content is unknown — read it.

`DirectCallBaseline` in `core/crates/urace-cost/` computes cost from the compiled pricing table. `TaskBidRequest.estimated_tokens` is provided by the requester. The sell side should use this token count with its own pricing, not trust the caller's cost claim.

`config.capability_flags.p2p_sell_enabled` and `p2p_borrow_enabled` control whether a node participates in each side of the market. Currently these flags are set but not checked in the execution paths.

## Gap

1. `work_market_rpc.rs` content unknown — may be a stub.
2. No sell-side pricing logic: when Node B receives a bid request, the price it offers is not computed from the token count in the request.
3. No configurable sell-side discount (e.g. 50% of direct cost).
4. `p2p_sell_enabled` flag not enforced: even with it false, Node B would respond to bid requests.

## Changes required

### `core/crates/urace-work/src/work_market_rpc.rs`

Read the file. If it is a stub, implement:

`struct SellSideRpc { discount_pct: f64 }` — discount from direct cost (default 50%).

`SellSideRpc::compute_bid(task_type: &str, estimated_tokens: u64) -> f64`:
- Uses `DirectCallBaseline::new().estimate_direct_cost("claude-sonnet-4-6", estimated_tokens, 0)`.
- Returns `direct_cost * (1.0 - discount_pct)`.

`SellSideRpc::handle_bid_request(req: &TaskBidRequest, our_peer_id: &str, sell_enabled: bool) -> Option<TaskBid>`:
- Returns `None` if `!sell_enabled`.
- Returns `None` if `req.estimated_tokens == 0`.
- Constructs and returns `TaskBid { peer_id, task_id, bid_usd, capability_attestation, transaction_id }`.

### `core/crates/urace-p2p/src/p2p_service.rs`

Wire `SellSideRpc::handle_bid_request` into `handle_task_bid_request` (Sprint 74) using `config.capability_flags.p2p_sell_enabled`.

### `core/crates/urace-work/tests/sell_side_rpc.rs` (new)

```
1. Create SellSideRpc { discount_pct: 0.5 }.
2. Compute bid for 1000 tokens.
3. Assert bid_usd == DirectCallBaseline.estimate * 0.5.
4. Assert handle_bid_request returns None when sell_enabled = false.
```

## Acceptance criteria

```sh
cargo test -p urace-work -- sell_side_rpc_pricing
cargo test -p urace-work -- sell_side_rpc_disabled

cargo test  # workspace green
```

## Dependencies

Sprint 74 (bid protocol), Sprint 73 (routing search)
