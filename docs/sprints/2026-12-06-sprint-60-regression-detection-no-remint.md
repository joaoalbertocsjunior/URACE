# Sprint 60 — Regression detection: no re-mint when quality went down

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

When a goal is re-worked after being reset to `Pending` (Sprint 58 re-queue path), and the new quality score is lower than the previous accepted score, the loop does not mint UCR and logs a regression warning.

## Background

`GoalStore::complete` in `core/crates/urace-goals/src/goal.rs` sets `should_mint = true` only when `score_delta > 0`. However, `score_delta` is an integer delta from the improvement step's `goal_score_delta` function (`cycle.rs:671`), not from the quality scorer.

The quality scorer path (`work_dispatch.rs:783–808`) calls `attempt_single_node_acceptance` which calls `handle_mint_signal`. There is no comparison against a previously stored quality score. A second pass that scores `0.4` after a first pass that scored `0.7` would still attempt acceptance (at `quality_score >= threshold`).

`AcceptedStateStore` in `core/crates/urace-state/src/accepted_state_store.rs` tracks `accepted_contributions` with a `quality_gate_score` field. The last accepted score is available via `ctx.accepted_state.snapshot().accepted_contributions.last()`.

## Gap

1. No comparison of `quality_score` against previously accepted score when re-dispatching a goal.
2. If a goal is reset to `Pending` and re-executed with worse output, it can still mint UCR.
3. No `RegressionDetected` audit event or `RuntimeEvent` variant.

## Changes required

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

After computing `quality_score` for the local execution path (around line 784), add:
```rust
// Regression detection: compare against last accepted score for this task.
let baseline_score = ctx.accepted_state.snapshot()
    .accepted_contributions
    .iter()
    .rev()
    .find(|c| c.work_id == task.task_id)
    .map(|c| c.quality_gate_score)
    .unwrap_or(0.0);

if quality_score < baseline_score - 0.05 {
    warn!(task_id = %task.task_id, quality_score, baseline_score,
          "regression detected: quality below previous accepted score — skipping acceptance");
    let _ = ctx.event_bcast.send(RuntimeEvent::RegressionDetected {
        task_id: task.task_id.clone(),
        previous_score: baseline_score,
        current_score: quality_score,
    });
    let evt = AuditEvent::new(AuditKind::WorkFailed, "daemon",
        serde_json::json!({
            "work_id": task.task_id,
            "reason": "regression",
            "previous_score": baseline_score,
            "current_score": quality_score,
        }));
    let _ = ctx.audit.record(evt);
    ctx.work_market.complete_job();
    continue;
}
```

Apply the same guard in the OpenHands execution path (`work_dispatch.rs:613–658`).

### `core/crates/urace/src/runtime_loop/runtime_event.rs`

Add variant:
```rust
RegressionDetected { task_id: String, previous_score: f64, current_score: f64 },
```

### `core/crates/urace-state/src/accepted_state_store.rs`

Verify (read-only) that `AcceptedContribution` has `work_id: String` and `quality_gate_score: f64` fields. If `work_id` is missing, add it (it should map from the `work_id` passed to `register_candidate`).

## Acceptance criteria

```sh
# Unit test: second pass with lower score does not reach acceptance
cargo test -p urace -- regression_detection_blocks_mint

# Unit test: second pass with same or higher score proceeds normally
cargo test -p urace -- regression_detection_allows_improvement

cargo test  # workspace green
```

## Dependencies

Sprint 58 (re-queue path exists so the same goal can be dispatched twice)
