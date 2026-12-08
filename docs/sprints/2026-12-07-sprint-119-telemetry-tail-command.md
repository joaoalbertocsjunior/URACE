# Sprint 119 — urace telemetry --tail: surface loop events for operator debugging

**Date:** 2026-12-07
**Status:** ✅ Done

## Goal

Operators have no fast way to inspect what the runtime loop has been doing. `state/telemetry.jsonl` accumulates `TelemetryEvent` records but there is no CLI to read them. This sprint adds `urace telemetry --tail N` to print the last N events in a human-readable table.

## Background

- `TelemetryEmitter` (urace-goals crate) buffers events and flushes to `state/telemetry.jsonl` as an HMAC-signed journal.
- `TelemetryEvent` fields: `event_type`, `peer_id`, `payload` (JSON object), `at` (timestamp string).
- Sprint 98 (audit log CLI reader) was explicitly deferred because this command covers the same operator need.

## Changes made

- `cli.rs`: Added `TelemetryArgs { tail: usize }` and `Commands::Telemetry(TelemetryArgs)` variant.
- `main.rs`: Added `handle_telemetry()` — reads `state/telemetry.jsonl`, takes last `--tail` lines, parses JSON, formats as `timestamp | event_type | peer_id | detail` table. Handles missing file and empty file gracefully.
- `main.rs`: Import `TelemetryArgs`; dispatch arm `Commands::Telemetry(args) => handle_telemetry(&root, &args).await?`.

## Acceptance criteria

```sh
urace telemetry --tail 20
```

Prints the 20 most recent events from `state/telemetry.jsonl` as a formatted table. Prints a friendly message when no data exists. No crash on missing state directory.

## Dependencies

Sprint 17 (goal lifecycle observability, TelemetryEmitter), Sprint 115 (status --full)
