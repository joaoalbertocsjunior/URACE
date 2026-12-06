# Sprint 50 — TUI live event subscription

**Date:** 2026-12-06  
**Branch:** main

## Goal

Close G9: TUI renders live work-queue length, UCR balance, and mint events from the
running daemon instead of polling static snapshot files.

## Root cause

The existing `urace tui` subcommand polled `state.json` on every render tick.  No
in-process channel existed between the runtime loop and any live consumer.

## Changes

### `urace/src/runtime_loop/runtime_event.rs` (new)

`RuntimeEvent` enum with two variants:

| Variant | Fields | Emitted |
|---------|--------|---------|
| `CycleCompleted` | `cycle`, `work_queue_len`, `credit_balance_ucr`, `last_cycle_at` | end of every `run_one_cycle` |
| `CreditMinted` | `goal_id`, `amount_ucr` | immediately after `credit_ledger.credit()` succeeds |

### `urace/src/runtime_loop/mod.rs`

- Declared `pub mod runtime_event` and imported `RuntimeEvent`.
- Added `pub event_bcast: tokio::sync::broadcast::Sender<RuntimeEvent>` to `LoopContext`.
- Wired in constructor: `tokio::sync::broadcast::channel(64).0`.

### `urace/src/runtime_loop/cycle.rs`

Emits `RuntimeEvent::CycleCompleted` after the status update block at the end of
`run_one_cycle`.  Uses `let _ = ...send(...)` — slow receivers are silently dropped
(lossy channel is intentional).

### `urace/src/runtime_loop/settlement_trigger.rs`

Emits `RuntimeEvent::CreditMinted` immediately after `credit_ledger.credit()`
returns `Ok`.

### `urace/src/cli.rs`

Added `--tui: bool` flag to `RunArgs`.

### `urace/src/main.rs`

When `args.tui == true`:

1. Subscribes to `ctx.event_bcast`.
2. Spawns an async task that receives `RuntimeEvent` and updates a shared
   `Arc<parking_lot::Mutex<App>>` (prepends log lines, updates `lifecycle`).
3. Spawns a `tokio::task::spawn_blocking` task that runs the full crossterm/ratatui
   render loop, calling `app.refresh_vitals()` for file-based fields and rendering
   at ≤100 ms intervals.

## Result

Build passes. 0 test regressions. G9 closed.
