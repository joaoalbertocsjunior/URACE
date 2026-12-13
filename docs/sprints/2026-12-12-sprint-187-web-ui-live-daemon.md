# Sprint 187 — Web UI live daemon connection

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

Web UI routes (`/api/vitals`, `/api/goals`, `/api/work`, `/api/logs`) currently read cold state files. Wire them to `RuntimeHandle` via Axum state so they query live daemon data. Add a `/api/events` Server-Sent Events endpoint that streams `RuntimeEvent` JSON. HTMX panels on the goals and vitals pages subscribe to SSE and update without full page reload. This makes the web UI reflect live system state rather than the last flush to disk.

## Background

- `core/crates/urace-web/src/` — Axum-based web server; route handlers read `state/*.jsonl` files
- `urace-mcp/src/server.rs` — `RuntimeHandle` with request/response channel; not yet wired into Axum state
- `urace/src/runtime_loop/mod.rs` — `BroadcastSender<RuntimeEvent>` available on `LoopContext`
- HTMX templates in `urace-web/src/templates/` or static HTML files

## Changes required

### `core/crates/urace-web/src/` (api handlers)

Refactor each API handler to accept `axum::Extension<Arc<RuntimeHandle>>` from Axum state:
- `GET /api/vitals` — sends `VitalsQuery` request to daemon; returns JSON response
- `GET /api/goals` — sends `GoalList` request; returns JSON array
- `GET /api/work` — sends `WorkList` request; returns JSON array
- `GET /api/logs` — sends `TelemetryTail { n: 50 }` request; returns JSON array

Add `RuntimeHandle` to `AppState` struct passed to `Router::with_state()`.

### SSE endpoint (`/api/events`)

Add `GET /api/events` handler that subscribes to `BroadcastSender<RuntimeEvent>` and streams each event as an SSE message with `data: <json>\n\n` encoding. Use `axum::response::sse::Sse` with a `tokio_stream::wrappers::BroadcastStream` adapter.

### HTMX panels

In `goals.html` and `vitals.html` templates: add `hx-sse="connect:/api/events swap:message"` on the panels that display live counts. Each incoming SSE message triggers a panel refresh via `hx-get` on the relevant API endpoint. No full page reload.

### `urace/tests/web_live.rs`

New test file. Test `web_vitals_reflects_live_state`: start an Axum test server with a live `RuntimeHandle`; dispatch a task via the daemon; query `/api/vitals` via `axum_test::TestClient`; assert `cycle_count >= 1` before the state file would have flushed.

## Acceptance criteria

```sh
cargo test -p urace --test web_live -- web_vitals_reflects_live_state
```

## What this closes

G137 — web UI reads state files rather than querying the live daemon; operators see stale data and there is no real-time update mechanism.

## Dependencies

Sprint 186
