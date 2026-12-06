# Sprint 119 — urace telemetry --tail: surface loop events for operator debugging

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

When a first-time user runs `urace run` and nothing appears to happen, they have no way to understand why without reading raw JSONL files. `RuntimeEvent` variants are broadcast but only consumed by the TUI. This sprint adds `urace telemetry --tail N` that prints the last N runtime events from `state/telemetry.jsonl` in human-readable form, giving operators a debug surface without TUI.

## Background

- `RuntimeEvent` is broadcast via `BroadcastSender<RuntimeEvent>` in `LoopContext`.
- TUI (`urace-tui`) subscribes to this broadcast. No CLI command reads it.
- `state/telemetry.jsonl` exists (written by telemetry module) but is not surfaced in CLI.
- Useful events: `TaskDispatched`, `TaskCompleted`, `CacheHit`, `BudgetExhausted`, `AuthorityDenied`, `SettlementSkipped`, `BidReceived`.

## Changes required

- Add `Telemetry` subcommand to the CLI with `--tail N` flag (default: 20).
- Read `state/telemetry.jsonl` tail-N lines, parse each as `RuntimeEvent` JSON.
- Format as a human-readable table: `timestamp | event_type | task_id | detail`.
- Example output:
  ```
  12:01:03  TaskDispatched   sync-src-1   capability=code
  12:01:04  TaskCompleted    sync-src-1   quality=0.82, minted=50 UCR
  12:01:05  CacheHit         sync-src-1   asset=feature-abc123
  ```

## Acceptance criteria

```sh
urace run --cycles 3 && urace telemetry --tail 10
```

Prints ≥ 3 event lines. No panics on empty file or missing state dir.

```sh
cargo test --workspace
```

Green.

## Dependencies

Sprint 53 (RuntimeEvent expansion), Sprint 93 (feature index, state dir structure)
