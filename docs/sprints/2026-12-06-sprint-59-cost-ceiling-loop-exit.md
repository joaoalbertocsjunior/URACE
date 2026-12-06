# Sprint 59 — Cost ceiling loop exit

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

The runtime loop stops dispatching new work when cumulative USD spend reaches a configurable budget ceiling. Operators set the ceiling in config; the daemon logs a clear message and transitions to maintenance mode rather than silently continuing.

## Background

`BudgetReservationStore` in `core/crates/urace-cost/src/lib.rs` handles per-task pre-dispatch reservations. Per-scope USD caps exist: `state/budget_usd_caps.json` is loaded in `work_dispatch.rs:115`. When a scope cap is reached, individual tasks in that scope are paused.

However, there is no **global** budget ceiling. The `ResourcesConfig` in `core/crates/urace/src/config.rs` has only an `effort` field (Low/Medium/High). No `max_total_usd` or `daily_budget_usd` field exists.

`CostLedger::total_cost_usd_for_scope` in `core/crates/urace-cost/src/cost_tracker.rs` can compute spend per scope; there is no `total_cost_usd_all_scopes()` method.

## Gap

1. No global USD ceiling — operators cannot set a hard "stop spending" limit.
2. `CostLedger` has no method to aggregate spend across all scopes.
3. No "budget exhausted" loop transition — the loop continues dispatching regardless of spend.
4. No `RuntimeEvent` variant for budget exhaustion.

## Changes required

### `core/crates/urace/src/config.rs`

Add to `ResourcesConfig`:
```rust
/// Maximum total USD spend across all scopes before the loop stops dispatching work.
/// 0.0 means no global limit (default).
#[serde(default)]
pub max_total_usd: f64,
```

### `core/crates/urace-cost/src/cost_tracker.rs`

Add method to `CostLedger`:
```rust
pub fn total_cost_usd_all_scopes(&self) -> f64
```
Iterates `self.records()` and sums all `cost_usd` values.

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

At the top of `dispatch_work`, before the per-task loop, add a global ceiling check:
```rust
let global_ceiling = ctx.config.resources.max_total_usd;
if global_ceiling > 0.0 {
    let total_spent = ctx.cost_ledger.total_cost_usd_all_scopes();
    if total_spent >= global_ceiling {
        warn!(spent = total_spent, ceiling = global_ceiling,
              "global USD budget ceiling reached — skipping all work dispatch this cycle");
        let _ = ctx.event_bcast.send(RuntimeEvent::BudgetExhausted {
            spent_usd: total_spent,
            ceiling_usd: global_ceiling,
        });
        return Ok(());
    }
}
```

### `core/crates/urace/src/runtime_loop/runtime_event.rs`

Add variant:
```rust
BudgetExhausted { spent_usd: f64, ceiling_usd: f64 },
```

### `core/crates/urace/src/main.rs` — `handle_doctor`

Add a budget status line showing `total_spent_usd` vs `max_total_usd` (when configured):
```
Budget:
  Spent:    $0.0023
  Ceiling:  $5.00    ← if configured
  Status:   ok
```

## Acceptance criteria

```sh
# Unit test: dispatch returns Ok early when ceiling exceeded
cargo test -p urace -- cost_ceiling_blocks_dispatch

# CLI smoke test:
urace config set resources.max_total_usd 0.001
urace run --cycles 2
# Should log "global USD budget ceiling reached"

cargo test  # workspace green
```

## Dependencies

Sprint 58 (quality threshold exit, config struct extensions)
