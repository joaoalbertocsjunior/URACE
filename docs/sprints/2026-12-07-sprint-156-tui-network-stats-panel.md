# Sprint 156 — TUI network stats panel

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

`urace-tui` gains a third panel, "Network", showing live peer count, top-3 peers by reputation, last gossip event age, DHT routing table size, and total cache hits. Panel updates on `RuntimeEvent::CacheHit`, `RuntimeEvent::PeerConnected`, and `RuntimeEvent::PeerDropped`. The latter two variants are added to `RuntimeEvent` if not present.

## Background

`urace-tui/src/` currently has two panels: work queue and ledger. It subscribes to `LoopContext.event_bcast` (a broadcast channel of `RuntimeEvent`). `RuntimeEvent` already has `CacheHit { task_id, asset_id }` (wired in Sprint 107). `PeerConnected` and `PeerDropped` are not present — they need to be added so `p2p_service.rs` can emit them and the TUI can react.

The network panel sits to the right of the existing panels in the ratatui layout. DHT routing table size comes from `P2PService::routing_table_size()`. Cache hit total comes from the `p2p_routing_counters.cache_hits` atomic.

## Changes required

### `core/crates/urace/src/runtime_loop/runtime_event.rs`

Add variants:

```rust
PeerConnected { peer_id: String },
PeerDropped { peer_id: String },
```

### `core/crates/urace-p2p/src/p2p_service.rs`

Emit `PeerConnected` / `PeerDropped` via the event broadcaster when the routing table changes. Add `routing_table_size() -> usize` method.

### `core/crates/urace-tui/src/`

Add `network_panel.rs` (or extend `lib.rs`):
- Subscribes to `PeerConnected`, `PeerDropped`, `CacheHit`
- Renders: `Peers: N | DHT table: M entries | Cache hits: K | Last gossip: Xs ago`
- Top-3 peers list from `reputation_ledger.top_n_peers(3)`

## Acceptance criteria

```sh
cargo test -p urace-tui -- network_panel_renders_peer_count
cargo test -p urace-tui -- network_panel_updates_on_cache_hit
cargo test --workspace
```

`network_panel_renders_peer_count`: sends `PeerConnected` event, asserts panel text contains "Peers: 1".
`network_panel_updates_on_cache_hit`: sends `CacheHit` event, asserts cache hit counter increments in panel.

## What this closes

The TUI shows work queue and ledger state. It shows nothing about the P2P network. An operator watching the TUI during a borrow cycle sees tasks processed but cannot see whether they came from a cache hit on a remote peer or a local executor. The network stats panel closes the observability gap for P2P routing.

## Dependencies

Sprint 155 (P2P service peer events), Sprint 107 (CacheHit event)
