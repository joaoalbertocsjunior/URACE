# Sprint 186 — TUI live event streaming

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

Replace the 500ms file-polling loop in `urace-tui/src/app.rs` with a subscription to the existing `BroadcastSender<RuntimeEvent>` channel (wired in Sprint 50). The TUI receives `TaskDispatched`, `TaskCompleted`, `PeerConnected`, `SettlementFailed`, and other `RuntimeEvent` variants in real time. Work queue and network panels update on event receipt, not on tick. The 500ms tick is retained only for the clock and uptime display. This eliminates a 500ms latency floor on all operator-visible state changes and removes stale reads from the state file path.

## Background

- `urace-tui/src/app.rs` — `App::tick()` reads `state/telemetry.jsonl` via file I/O every 500ms; `App::new()` does not subscribe to `BroadcastSender`
- `urace-tui/src/ui.rs` — work queue panel and network panel driven by `App` state
- `urace/src/runtime_loop/mod.rs` — `BroadcastSender<RuntimeEvent>` available on `LoopContext`
- `runtime_event.rs` — `RuntimeEvent` variants: `TaskDispatched`, `TaskCompleted`, `PeerConnected`, `PeerDropped`, `SettlementFailed`

## Changes required

### `urace-tui/src/app.rs`

Add `event_rx: Option<tokio::sync::broadcast::Receiver<RuntimeEvent>>` field to `App`. Add `App::with_event_channel(rx)` constructor. In the main event loop, `tokio::select!` on:
- `tick_interval` (500ms) → update clock/uptime only
- `event_rx.recv()` → dispatch to `App::handle_runtime_event(&event)`

`handle_runtime_event` match arms:
- `TaskDispatched` → push to `work_queue` list (bounded at 100 entries, evict oldest)
- `TaskCompleted` → update task status in `work_queue`
- `PeerConnected` → increment `peer_count`
- `PeerDropped` → decrement `peer_count`
- `SettlementFailed` → push to `error_log` list

Remove file-read calls from `tick()`.

### `urace-tui/src/ui.rs`

No structural change needed; panels already read from `App` state fields. Update documentation comment to note that state is event-driven.

### `urace/tests/tui_live_events.rs`

New test file. Test `tui_work_queue_updates_on_event`: create an `App` with a live broadcast channel; send a `TaskDispatched` event via the sender; call `handle_runtime_event` on the receiver side; assert `app.work_queue.len() == 1` without waiting for the 500ms tick.

## Acceptance criteria

```sh
cargo test -p urace --test tui_live_events -- tui_work_queue_updates_on_event
```

## What this closes

G136 — the TUI polls cold state files every 500ms instead of subscribing to live `RuntimeEvent`s; operators see stale data with a fixed latency floor and the system performs avoidable file I/O on every tick.

## Dependencies

Sprint 184
