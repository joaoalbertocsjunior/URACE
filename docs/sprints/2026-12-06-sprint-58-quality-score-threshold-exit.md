# Sprint 58 — Quality score threshold exit condition

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

A goal that reaches a configured quality threshold stops being re-planned and re-dispatched. Work below the threshold is re-queued for another pass. The loop exits gracefully when all active goals have met their thresholds.

## Background

The `HeuristicQualityScorer` in `core/crates/urace-qualification/src/quality_scorer.rs` returns a `f64` in `[0.0, 1.0]`. The `DEFAULT_QUALITY_FLOOR` in `core/crates/urace-qualification/src/quality_floor.rs` is `0.6`.

In `core/crates/urace/src/runtime_loop/work_dispatch.rs:626`:
```rust
if succeeded && quality_score >= 0.5 {
    // attempt acceptance
}
```
The threshold `0.5` is hardcoded. There is no configurable `quality_threshold` field in `RuntimeConfig` or `AutoGoalsConfig`.

After a goal completes (`GoalStore::complete` in `core/crates/urace-goals/src/goal.rs`), it transitions to `GoalStatus::Completed`. There is no re-queue path: a goal that produced a low-quality result stays completed and never retries.

`goal_score_delta` in `core/crates/urace/src/runtime_loop/cycle.rs:671` returns `None` for unknown scopes, so goals with scopes other than `"sources"` or `"work_market"` never complete via the improvement step.

## Gap

1. `quality_threshold` is not configurable — the `0.5` constant is scattered across `work_dispatch.rs:626` and not tied to `QualityFloor::DEFAULT_QUALITY_FLOOR`.
2. No re-queue path: when `quality_score < threshold` the goal silently stays completed with a poor result. The loop will not retry.
3. No threshold exit condition: the loop does not detect "all goals above threshold" and cleanly stop (or switch to maintenance mode).

## Changes required

### `core/crates/urace/src/config.rs`

Add to `AutoGoalsConfig`:
```rust
/// Minimum quality score [0.0, 1.0] required before a goal is considered done.
/// Results below this re-queue the goal for another improvement pass.
/// Default: 0.6 (matches DEFAULT_QUALITY_FLOOR in urace-qualification).
#[serde(default = "default_quality_threshold")]
pub quality_threshold: f64,
```
Add `fn default_quality_threshold() -> f64 { 0.6 }`.

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

Replace the hardcoded `0.5` at line 626 with `ctx.config.auto_goals.quality_threshold`.

Add a re-queue branch: when `quality_score < ctx.config.auto_goals.quality_threshold` and the task is goal-prefixed, call `ctx.goal_store.reset_to_dormant(goal_id)` (already exists in `goal.rs`) to push the goal back to `Pending` for another cycle.

Add an audit event `AuditKind::WorkFailed` with `reason: "below_quality_threshold"` when re-queuing.

### `core/crates/urace-goals/src/goal.rs`

Verify `reset_to_dormant` already exists (it does, used by stuck-goal recovery). No change needed.

### `core/crates/urace/src/runtime_loop/cycle.rs`

In `run_one_cycle`, after `run_improvement_step`, add a check:
```rust
let all_goals_met = ctx.goal_store.active_goals().iter().all(|g| {
    g.score_delta.map(|d| d >= 0).unwrap_or(false)
        && g.status == GoalStatus::Active
});
```
If `all_goals_met` and `active_goals` is non-empty, emit a `RuntimeEvent::AllGoalsMet` broadcast event and log INFO. Do not stop the loop automatically — operators control shutdown.

### `core/crates/urace/src/runtime_loop/runtime_event.rs`

Add variant:
```rust
AllGoalsMet { goal_count: usize },
```

## Acceptance criteria

```sh
# Unit test: re-queue fires when score below threshold
cargo test -p urace -- quality_threshold_requeue

# Integration: set threshold to 1.0 (never met), assert goal returns to Pending
cargo test -p urace -- quality_threshold_always_requeue
```

`cargo test` (workspace) passes.

## Dependencies

Sprint 57 (planner integration wired)
