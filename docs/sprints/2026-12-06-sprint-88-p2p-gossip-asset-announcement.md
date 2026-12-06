# Sprint 88 — P2P gossip: asset announcement broadcast

**Date:** 2026-12-06
**Status:** Planned

## Goal

When Node A registers a new asset in its `AssetRegistry`, it broadcasts an `AssetAnnouncement` gossip message to its connected peers. Peers cache the announcement so they can route future borrowers to Node A without a full Kademlia lookup.

## Background

`GossipKind` exists (Sprint 38/39 added strum derives). The gossip net-types module is in `core/crates/urace-p2p/` (inferred from Sprint 39 `parking_lot` sweep of gossip net-types).

Sprint 72 adds `AssetRegistry::register` calls after goal completion. Currently registrations are local only — no peer learns that Node A has a new capability available.

A simple gossip approach: when `AssetRegistry::register` is called, the loop emits a `RuntimeEvent::AssetRegistered` event. The P2P service subscribes to this event and gossips the asset announcement to all connected peers.

## Gap

1. No `AssetAnnouncement` gossip message type.
2. No gossip emit path after asset registration.
3. Receiving peers have no "remote asset cache" — only their own registry.
4. `RuntimeEvent::AssetRegistered` variant does not exist.

## Changes required

### `core/crates/urace/src/runtime_loop/runtime_event.rs`

Add variant:
```rust
AssetRegistered {
    feature_id: String,
    capability_tag: String,
    owner_peer_id: String,
},
```

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

After `registry.register(...)` succeeds (Sprint 72), emit:
```rust
let _ = ctx.event_bcast.send(RuntimeEvent::AssetRegistered {
    feature_id: task.task_id.clone(),
    capability_tag: capability_tag.clone(),
    owner_peer_id: "daemon".to_owned(),
});
```

### `core/crates/urace-p2p/src/p2p_service.rs`

Add `remote_asset_cache: Arc<DashMap<String, (String, String)>>` to `P2PService`:
- Key: `capability_tag`, Value: `(feature_id, owner_peer_id)`.

Add gossip message variant `AssetAnnouncement { feature_id, capability_tag, owner_peer_id }` to `KademliaMessage` or the gossip message enum.

In `start_async`, subscribe to the runtime event broadcast and when `AssetRegistered` arrives, send gossip to all connected peers.

On receiving `AssetAnnouncement` from a peer: insert into `remote_asset_cache`.

### `core/crates/urace-p2p/src/peer_task_router.rs`

In `route_task`, before Kademlia lookup, check `service.remote_asset_cache.get(&capability)`. If found, prefer that peer.

## Acceptance criteria

```sh
# Two-node test: A registers asset, B receives announcement, B routes to A
cargo test -p urace-p2p --features full_p2p_test -- gossip_asset_announcement

cargo test  # workspace green
```

## Dependencies

Sprint 72 (asset registry), Sprint 77 (two-node integration), Sprint 80 (network CLI)
