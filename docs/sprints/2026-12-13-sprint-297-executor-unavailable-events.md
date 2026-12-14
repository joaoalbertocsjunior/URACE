# Sprint 297 — ExecutorUnavailable telemetry events per class

**Date:** 2026-12-13  **Closes:** G187  **Status:** Done

`urace/src/circuit_breaker.rs` — `record_failure_classified()` now returns `BreakerTransition` enum: `Unchanged` / `NowOpen { retry_in_secs: u64 }`. Callers check the transition and act — the breaker itself emits nothing (it has no channel). This keeps `circuit_breaker.rs` dependency-free.

Wiring in `urace/src/runtime_loop/work_dispatch.rs`: after every `record_failure_classified(class, &error)` call, match on `BreakerTransition::NowOpen { retry_in_secs }` → call `ctx.event_tx.send(RuntimeEvent::ExecutorUnavailable { class, reason: error.to_string(), retry_in_secs })`. Same pattern in `openhands_adapter.rs` error path and `retry_engine.rs` exhaustion path — both pass the transition back up to the dispatch layer where `ctx.event_tx` is accessible. Retry exhaustion emits `NowOpen` with `retry_in_secs = u64::MAX` (give-up signal).

`urace/src/runtime_event.rs` — `RuntimeEvent::ExecutorUnavailable { class: ExecutorClass, reason: String, retry_in_secs: u64 }`.

Proactive token-budget skip (Sprint 296) also emits `ExecutorUnavailable` with `reason: "token_budget_exhausted"`, `retry_in_secs` = seconds until midnight.

`urace-tui/src/app.rs` — per-class status indicator: class name + "unavailable, retry in Xs." `state/telemetry.jsonl` append.

Tests: `breaker_transition_returns_now_open`; `executor_unavailable_event_emitted_on_circuit_open`; `token_budget_skip_emits_unavailable_event`.
