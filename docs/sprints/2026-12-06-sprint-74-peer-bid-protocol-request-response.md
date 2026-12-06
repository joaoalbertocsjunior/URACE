# Sprint 74 — Peer bid protocol: request/response wire types

**Date:** 2026-12-06
**Status:** Planned

## Goal

Node A sends a `TaskBidRequest` to Node B via UDP. Node B responds with a `TaskBid` or silently drops the request if it cannot serve the capability. The bid is received by Node A's router and reflected in `RoutingDecision::Borrow`.

## Background

`PeerTaskRouter::route_task` in `core/crates/urace-p2p/src/peer_task_router.rs:104` sends `KademliaMessage::TaskBidRequest` to K-closest peers and waits `RPC_TIMEOUT_SECS` for `TaskBidResponse` replies.

`KademliaMessage` is defined in `core/crates/urace-p2p/src/transport.rs`. `TaskBidRequest` and `TaskBid` wire types are in `peer_task_router.rs:27–48`.

`route_with_cost_check` (the method called from `work_dispatch.rs:246`) is not in the grep results of the current file read — it needs to be verified in `peer_task_router.rs`. It likely exists as a wrapper around `route_task` that compares `peer.bid_usd < direct_usd`.

The two-node test from Sprint 47 (`p2p_two_node.rs`) exercises the routing table but uses pre-seeded synthetic bids injected directly, not real `TaskBidRequest` → `TaskBidResponse` UDP exchange.

## Gap

1. No test fires real `TaskBidRequest` over UDP and receives a real `TaskBidResponse`.
2. The `PeerTaskRouter` bid-collection loop has a timeout but no test verifying the timeout fires correctly.
3. `route_with_cost_check` may not exist — needs verification.
4. No `bid_response_handler` on the receiver side: when Node B receives a `TaskBidRequest`, there is no code path that constructs and sends a `TaskBidResponse`.

## Changes required

### `core/crates/urace-p2p/src/peer_task_router.rs`

Verify `route_with_cost_check` exists. If not, add it:
```rust
pub async fn route_with_cost_check(
    &self,
    task_id: &str,
    task_type: &str,
    local_cost_usd: f64,
    model: &str,
    estimated_tokens: u64,
    output_tokens: u64,
) -> RoutingDecision
```
If `winning_bid.bid_usd < direct_cost`, return `Borrow { peer: winning_bid }`. Else `ExecuteLocally`.

### `core/crates/urace-p2p/src/p2p_service.rs`

Add `handle_task_bid_request(msg: &InboundMessage, service: &P2PService) -> Option<KademliaMessage>`:
- Deserialises `TaskBidRequest` from `msg.payload`.
- Checks `service.config.p2p_sell_enabled` (or capability flag).
- If willing, constructs `TaskBid` with a computed `bid_usd` (use `DirectCallBaseline::new().estimate_direct_cost(model, tokens, 0) * 0.5` as default bid = 50% of direct cost).
- Returns `Some(KademliaMessage::TaskBidResponse { payload: serde_json::to_string(&bid) })`.

Wire this handler into the inbound receive loop in `start_async`.

### `core/crates/urace-p2p/tests/bid_protocol.rs` (new)

```
1. Start two P2PService instances on 127.0.0.1:0 (real UDP).
2. Bootstrap B to A.
3. A.task_router.route_task("t1", "planning", 1000, 0.01).await
4. Assert result is TaskBid with peer_id == B.peer_id and bid_usd < 0.01.
```

## Acceptance criteria

```sh
cargo test -p urace-p2p -- bid_protocol_real_udp
# passes: B responds to A's bid request; A gets Borrow decision

cargo test  # workspace green
```

## Dependencies

Sprint 55 (P2P routing counters), Sprint 47 (two-node UDP test infrastructure)
