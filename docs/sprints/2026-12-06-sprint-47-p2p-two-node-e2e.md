# Sprint 47 — Cross-process P2P integration test

**Date:** 2026-12-06  
**Branch:** main

## Goal

Close G2: prove the full P2P routing path end-to-end with two real UDP nodes —
discover, bid, route, and settle both ledger sides.

## Gap closed

**G2** — no cross-process P2P integration test.

## Root cause found during survey

`P2PService::handle_inbound` silently dropped `TaskBidRequest` messages
(`_ => {}` at the end of the match), so `PeerTaskRouter::route_task` always
timed out and returned a self-bid → `RoutingDecision::ExecuteLocally`.

## Changes

### `urace-p2p/src/p2p_service.rs`

Added bid responder arm to `handle_inbound`:

```rust
KademliaMessage::TaskBidRequest { node_id, task_id, value: _, transaction_id } => {
    table.write().await.add(NodeInfo::new(&node_id, &from_addr));
    let bid = crate::peer_task_router::TaskBid {
        peer_id: local_id.to_owned(),
        task_id: task_id.clone(),
        bid_usd: 0.0001,
        capability_attestation: "subprocess".to_owned(),
        transaction_id: transaction_id.clone(),
        peer_addr: String::new(),
    };
    if let Ok(bid_value) = serde_json::to_value(&bid) {
        let reply = KademliaMessage::TaskBidResponse { ... };
        let _ = transport.send(&from_addr, &reply).await;
    }
}
```

### `urace/tests/p2p_two_node.rs` (new)

Two-node tokio test:
1. Node A starts on `0.0.0.0:0` (OS-assigned port).
2. Node B starts on `0.0.0.0:0`, bootstraps pointing at A.
3. 300 ms wait for discovery + bid response.
4. `router_a.route_with_cost_check(...)` — asserts `Borrow { peer }` with `peer_id == "nodedddd"`.
5. `CreditLedger` debit on A, credit on B — asserts correct balances.

## Result

`cargo test -p urace -- p2p_two_node` passes. G2 closed.
