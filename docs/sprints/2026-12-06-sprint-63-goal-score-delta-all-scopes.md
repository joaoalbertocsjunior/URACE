# Sprint 63 — goal_score_delta covers all scopes

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

The `goal_score_delta` function in `cycle.rs` returns a meaningful delta for all goal scopes, not just `"sources"` and `"work_market"`. Goals with scopes like `"testing"`, `"runtime"`, or custom operator-defined scopes can complete via the improvement step.

## Background

`goal_score_delta` in `core/crates/urace/src/runtime_loop/cycle.rs:671` currently handles only two scopes:
- `"sources"` — keyed on `failed_syncs` or `sources_count`
- `"work_market"` — keyed on `pending_work`

The cold-start seeded goals (`mod.rs:266`) include `scope = "testing"`. That goal will never complete via `goal_score_delta` because `"testing"` is unhandled (falls through to `_ => None`).

`CycleMetrics` (line 61) only has `sources_count`, `failed_syncs`, and `pending_work`. To support more scopes, additional metrics need to be collected and stored.

## Gap

1. `"testing"` scope goal never completes.
2. `"runtime"` and `"rebootstrap"` scopes used by auto-goal suggestions (cycle.rs:596) never complete.
3. Operator-defined `goal_templates` (config.rs:129) can have any `target_metric`, but there is no path to close them via metric improvement.
4. `CycleMetrics` is too narrow to express improvement in arbitrary scopes.

## Changes required

### `core/crates/urace/src/runtime_loop/mod.rs`

Extend `CycleMetrics`:
```rust
pub struct CycleMetrics {
    pub sources_count: usize,
    pub failed_syncs: usize,
    pub pending_work: usize,
    /// Count of goals in Completed status this cycle.
    pub completed_goals: usize,
    /// Count of goals in Active status this cycle.
    pub active_goals: usize,
}
```

Extend `snapshot_metrics` in `cycle.rs` to populate the new fields:
```rust
completed_goals: ctx.goal_store.goals_by_status(GoalStatus::Completed).len(),
active_goals: ctx.goal_store.active_goals().len(),
```

### `core/crates/urace-goals/src/goal.rs`

Add method `GoalStore::goals_by_status(status: GoalStatus) -> Vec<Goal>` — iterates the DashMap and filters by status.

### `core/crates/urace/src/runtime_loop/cycle.rs`

Extend `goal_score_delta` match arms:
```rust
"testing" => {
    // If active goals decreased (work was done), consider it improved.
    let d = prev.active_goals as i64 - cur.active_goals as i64;
    if d > 0 { Some(d) } else { None }
}
"runtime" | "rebootstrap" => {
    // Runtime goals complete when binary validates (exit_code 0 from Launcher).
    // Approximate: completed_goals increased.
    let d = cur.completed_goals as i64 - prev.completed_goals as i64;
    if d > 0 { Some(d) } else { None }
}
_ => {
    // Generic: any decrease in pending_work is a positive delta.
    let d = prev.pending_work as i64 - cur.pending_work as i64;
    if d > 0 { Some(d) } else { None }
}
```

### `core/crates/urace/src/runtime_loop/mod.rs` — `LoopStatus`

Add `completed_goals_total: u64` to `LoopStatus` and update it in `run_one_cycle`.

## Acceptance criteria

```sh
# Unit test: testing scope goal scores a delta when active_goals decreases
cargo test -p urace -- goal_score_delta_testing_scope

# Unit test: unknown scope falls through to generic pending_work delta
cargo test -p urace -- goal_score_delta_generic_scope

cargo test  # workspace green
```

## Dependencies

Sprint 57 (planner wiring context)
