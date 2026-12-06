# Sprint 78 — Service registry capability filter in PeerTaskRouter

**Date:** 2026-12-06
**Status:** Planned

## Goal

`PeerTaskRouter` only sends `TaskBidRequest` to peers that have advertised the required capability. Peers without the capability are skipped, reducing unnecessary UDP traffic and preventing stale bids from low-capability peers.

## Background

`PeerTaskRouter::with_service_registry(registry: ServiceRegistry)` exists in `peer_task_router.rs:93`. When set, candidates are filtered to active services. `ServiceRegistry` is in `core/crates/urace-p2p/src/service_registry.rs` (inferred from import).

Currently, the routing table lookup sends `TaskBidRequest` to the K closest nodes regardless of their capability advertised in `PeerCapabilities` (`p2p_capabilities.rs:9`). `PeerCapabilities` has `executor: bool` and `storage: bool` flags.

The `KademliaTable` stores `NodeInfo` structs. `NodeInfo` likely has a `capabilities` field — this needs to be verified.

## Gap

1. `PeerTaskRouter::route_task` does not filter by capability before sending bid requests.
2. `ServiceRegistry` is wired via `with_service_registry` but nothing populates it with live peer capability data.
3. When P2P discovers a new peer, their capabilities are not stored in the routing table's `NodeInfo`.
4. No test verifies that a peer without `executor: true` does not receive a bid request for execution tasks.

## Changes required

### `core/crates/urace-p2p/src/kademlia.rs`

Verify `NodeInfo` struct. If it lacks a `capabilities: Option<PeerCapabilities>` field, add it.

Add `KademliaTable::closest_with_capability(node_id: &[u8; 20], k: usize, cap_filter: fn(&PeerCapabilities) -> bool) -> Vec<NodeInfo>`:
- Same as `closest_nodes` but filters by `node.capabilities.map(cap_filter).unwrap_or(true)`.

### `core/crates/urace-p2p/src/peer_task_router.rs`

In `route_task`, replace `routing_table.read().closest_nodes(...)` with `closest_with_capability(..., |caps| caps.executor)` for execution tasks.

For storage/planning tasks use the appropriate capability flag.

### `core/crates/urace-p2p/src/p2p_service.rs`

When a `KademliaMessage::Ping` or `KademliaMessage::FindNode` response arrives, include capabilities in the `NodeInfo` update. Add `capabilities` to `KademliaMessage::Pong` variant:
```rust
Pong { node_id: [u8; 20], transaction_id: String, capabilities: Option<PeerCapabilities> }
```

Populate `capabilities` from `P2PServiceConfig.capability_flags` on this node.

### `core/crates/urace-p2p/tests/capability_filter.rs` (new)

```
1. Create routing table with 3 nodes: A (executor=true), B (executor=false), C (executor=true).
2. Call closest_with_capability for executor.
3. Assert only A and C are returned (not B).
```

## Acceptance criteria

```sh
cargo test -p urace-p2p -- capability_filter_excludes_non_executor
cargo test  # workspace green
```

## Dependencies

Sprint 74 (bid protocol), Sprint 72 (capability tagging concepts)
