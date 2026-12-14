# Sprint 296 — Proactive token budget enforcement

**Date:** 2026-12-13  **Closes:** G186  **Status:** Done

`urace-cost/src/token_budget.rs` — `TokenBudgetTracker`: JSONL-backed at `state/token_usage.jsonl`; `record_usage(tokens: u64, task_type: &str, at_unix: u64)`; `used_today(day_start_unix: u64) -> u64`; `remaining_budget(config_max: u64, day_start_unix: u64) -> u64`.

Empirical estimate: `average_tokens_per_task_type(task_type: &str) -> u64` — computes p75 of last 20 same-`task_type` records from JSONL; returns 4000 if fewer than 5 observations (not 20 — lower bootstrap threshold). `estimate_next_task_tokens(task_type: &str) -> u64` uses empirical when available, 4000 otherwise. Estimate is updated every dispatch via `record_usage()` — no separate calibration step.

`urace/src/runtime_loop/work_dispatch.rs` — before dispatching any `AIAgent` or `LLMApi` class task: check `token_budget.remaining_budget() > estimate_next_task_tokens(task.scope)`. On insufficient budget: emit `RuntimeEvent::BudgetExhausted { kind: "token" }`, skip cycle. `NativeProcess`, `P2PPeer`, `ExternalApi` classes are not token-gated (they don't consume LLM tokens).

`urace/src/cli_runtime.rs` — `urace doctor` reports: today's tokens used, budget ceiling, remaining, and empirical average per seen task type.

Tests: `dispatch_skipped_when_token_budget_exhausted`; `empirical_estimate_updates_from_history`; `fallback_to_4000_before_5_observations`.
