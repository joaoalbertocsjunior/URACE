# Sprint 99 — Daily budget reset and spend report

**Date:** 2026-12-06
**Status:** Planned

## Goal

The daemon tracks daily USD spend in a rolling 24-hour window. When the window resets at midnight (UTC), the previous day's spend is archived to `state/spend_history.jsonl`. `urace status --full` shows today's spend and yesterday's total.

## Background

`CostLedger::total_cost_usd_all_scopes()` (Sprint 59) returns cumulative spend since daemon start. For 24h safe runs, the daily budget `max_total_usd` (Sprint 92) should be a 24h rolling window, not a lifetime limit.

`BudgetWindow` in `urace-authority` has `window_secs` and `max_ops`. It is a rolling window for authority operations, not for USD spend. No analogous "daily USD window" exists.

The `state/spend_history.jsonl` file does not exist.

## Gap

1. `max_total_usd` is a lifetime ceiling, not a daily one.
2. No daily reset mechanism.
3. No `spend_history.jsonl`.
4. `urace status --full` cannot show "today's spend" vs "yesterday's spend".

## Changes required

### `core/crates/urace-cost/src/cost_tracker.rs`

Add `CostLedger::total_cost_usd_since(since_unix: u64) -> f64`:
- Iterates `records()`, sums `cost_usd` where `at_unix >= since_unix`.
- `at_unix` needs to be on `CostRecord` — verify it exists; if not, add it using `std::time::UNIX_EPOCH` offset.

### `core/crates/urace/src/runtime_loop/mod.rs`

Add to `LoopContext`:
```rust
/// Start-of-today Unix timestamp (UTC midnight).
pub today_start_unix: u64,
```
Computed once at startup: `chrono::Utc::today().and_hms(0, 0, 0).timestamp() as u64`.

### `core/crates/urace/src/runtime_loop/work_dispatch.rs` — global ceiling check

Replace `total_cost_usd_all_scopes()` with `total_cost_usd_since(ctx.today_start_unix)` for the daily budget check.

### `core/crates/urace/src/runtime_loop/cycle.rs` — `run_one_cycle`

At the start of each cycle, check if the day has rolled over:
```rust
let midnight = compute_midnight_utc();
if midnight > ctx.today_start_unix {
    // Archive yesterday's spend to spend_history.jsonl
    let yesterday_spend = ctx.cost_ledger.total_cost_usd_since(ctx.today_start_unix);
    archive_daily_spend(ctx, ctx.today_start_unix, yesterday_spend).await;
    // Safety: mutate today_start_unix via raw pointer (same as intent_mismatch pattern).
    update_today_start_unix(ctx, midnight);
}
```

### `core/crates/urace/src/main.rs` — `handle_status --full`

Add yesterday vs today spend to the Cost section.

## Acceptance criteria

```sh
urace status --full
# → "Today: $0.0023 / $1.00  |  Yesterday: $0.0041"

cargo test -p urace-cost -- daily_spend_since_midnight
cargo test -p urace -- daily_budget_resets_at_midnight
cargo test  # workspace green
```

## Dependencies

Sprint 59 (cost ceiling), Sprint 92 (safe mode daily budget)
