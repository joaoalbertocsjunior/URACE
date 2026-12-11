# Sprint 125 — Peer health monitor with auto-reconnect

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Implement automatic peer reconnection logic so that when all bootstrap peers become unreachable (no pings received for 120 seconds), the daemon attempts to re-establish connectivity instead of going silent.

## Background

`P2PService::start_async()` calls `transport.bootstrap_ping()` once at startup (lines 299–309) but spawns no keep-alive task. If all bootstrap peers drop offline, the routing table goes stale and the node cannot re-sync. The `backon` crate is already in the workspace for exponential backoff. The `DashMap` type is already used in `p2p_service.rs` for `remote_asset_cache`.

## Changes required

### `urace-p2p/src/p2p_service.rs`

Add `pub peer_last_seen: Arc<DashMap<String, std::time::Instant>>` to `P2PService` struct; initialize to `Arc::new(DashMap::new())` in `new()`.

In the inbound message handler, insert `peer_last_seen.insert(peer_id.to_string(), std::time::Instant::now())` on every received message.

In `start_async()`, after the DHT self-lookup task (around line 394), spawn a background health check task that ticks every 30 seconds: for each entry in `peer_last_seen` where `now - last_seen > 120s`, call `transport.bootstrap_ping()` with exponential backoff on failure, logging at `debug!` on each failed attempt.

### `urace/src/main.rs`

In `handle_doctor()`, when P2P is enabled and `peer_last_seen.len() == 0`, push a warn issue: `"0 live peers — P2P enabled but no peers found. Check URACE_BOOTSTRAP_PEERS or run urace configure bootstrap"`.

## Acceptance criteria

```sh
cargo build -p urace-p2p
cargo test -p urace-p2p -- peer_health_monitoring
urace doctor --json | jq '.[] | select(.level=="warn") | .message' | \
    grep -q "0 live peers"
```

## What this closes

G84 (closed). Dead peers are never reconnected; `P2PService` has no reconnect loop; a node that loses all bootstrap peers stays isolated forever until the operator restarts it. This sprint makes the daemon self-healing: a node that loses connectivity will retry bootstrap peers automatically, without operator intervention.

## Dependencies

Requires `backon` (already in workspace). No breaking changes to existing `P2PService` API.
