# Sprint 85 — P2P sybil collateral enforcement in routing

**Date:** 2026-12-06
**Status:** Planned

## Goal

`PeerTaskRouter` only sends bid requests to peers that have passed the sybil collateral gate (`KademliaTable::with_min_collateral`). Peers with zero collateral are excluded from the candidate list. A test verifies that a peer without collateral does not receive bid requests.

## Background

`KademliaTable::with_min_collateral` exists in `kademlia.rs` (mentioned in CLAUDE.md). `MIN_COLLATERAL_UCR` is imported in `p2p_service.rs:7`.

`SybilRegistry` in `core/crates/urace-p2p/src/sybil_registry.rs` is imported in `p2p_service.rs`. It records `CollateralRecord` entries.

The admission gate `AdmissionGate` in `peer_discovery.rs` uses collateral checks. However, the routing path `closest_nodes` returns all K closest peers regardless of their collateral status once they're in the routing table.

After a peer passes `AdmissionGate` and is added to the routing table, their collateral status may have changed (e.g. they withdrew it). The routing table does not recheck collateral on each routing decision.

## Gap

1. `route_task` does not filter candidates by `MIN_COLLATERAL_UCR` at routing time.
2. A peer that passed admission but later had collateral go to zero is still routed.
3. No test for collateral-filtered routing.
4. `SybilRegistry::check_collateral(peer_id)` may or may not exist — needs verification.

## Changes required

### `core/crates/urace-p2p/src/peer_task_router.rs`

Add optional `sybil_registry: Option<Arc<SybilRegistry>>` field to `PeerTaskRouter`.

In `route_task`, after `closest_nodes`, filter candidates:
```rust
let candidates: Vec<_> = raw_candidates.into_iter()
    .filter(|node| {
        self.sybil_registry.as_ref()
            .map(|r| r.collateral_for(&node.peer_id) >= MIN_COLLATERAL_UCR)
            .unwrap_or(true) // allow all if no registry (dev mode)
    })
    .collect();
```

### `core/crates/urace-p2p/src/sybil_registry.rs`

Verify `SybilRegistry` has `collateral_for(peer_id: &str) -> u64` method. If not, add it — returns `0` for unknown peers.

### `core/crates/urace-p2p/tests/sybil_routing.rs` (new)

```
1. Create PeerTaskRouter with SybilRegistry.
2. Register peer-A with collateral 1000 UCR.
3. Register peer-B with collateral 0 UCR.
4. Add both to routing table with matching node IDs.
5. Run route_task for a task.
6. Assert only peer-A is in the candidate list (peer-B excluded).
```

## Acceptance criteria

```sh
cargo test -p urace-p2p -- sybil_routing_excludes_zero_collateral
cargo test  # workspace green
```

## Dependencies

Sprint 74 (bid protocol), Sprint 78 (capability filter)
