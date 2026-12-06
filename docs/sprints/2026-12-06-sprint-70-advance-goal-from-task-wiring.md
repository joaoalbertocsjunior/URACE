# Sprint 70 — advance_goal_from_task wiring: goal lifecycle closes on dispatch

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

`advance_goal_from_task` reliably transitions a goal from `Active` → `Completed` and fires the mint signal when real work was performed. The function is covered by a unit test that verifies the full state machine including the `real_work` gate.

## Background

`advance_goal_from_task` is defined in `core/crates/urace/src/runtime_loop/mod.rs` (search needed — it is called from `work_dispatch.rs:463` and `823`). It calls `ctx.goal_store.complete(goal_id, delta)` which returns a `MintSignal`.

The function is called with `real_work = ctx.planner_kind != "stub"` for the local path, and `real_work = true` unconditionally for P2P and OpenHands paths.

The `goal_id` is derived from the `task_id` prefix: `"goal-"` or `"auto-goal-"` are stripped. If the task has neither prefix, `advance_goal_from_task` is a no-op.

`GoalStore::complete` requires the goal to be in `Active` status. If `derive_work_from_goals` posts task `"auto-goal-X"` but the goal is in `Pending` (not `Active`), the complete call fails with `GoalError::InvalidTransition`.

## Gap

1. `advance_goal_from_task` function body is not visible in a single file — it may be an inline in `mod.rs`. It needs a dedicated function and unit test.
2. No test covers the `real_work = false` path (stub suppression).
3. No test covers the `"auto-goal-"` prefix stripping.
4. `GoalError::InvalidTransition` from `complete` is silently ignored — no warning is emitted.

## Changes required

### `core/crates/urace/src/runtime_loop/mod.rs`

Locate `advance_goal_from_task` (defined around line 500+ as a pub(super) fn). Verify it handles:
- `"goal-"` prefix → strip to get goal_id.
- `"auto-goal-"` prefix → strip to get goal_id.
- Neither prefix → return early.
- `GoalError::InvalidTransition` → log `warn!`.
- `real_work = false` → call `ctx.stub_mint_suppressed_total.fetch_add(1, ...)` and return without minting.

Add `warn!` for `GoalError::InvalidTransition` if not already present.

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

Before calling `advance_goal_from_task`, call `ctx.goal_store.mark_active(goal_id)` if the goal is currently `Pending` (defensive guard against the `InvalidTransition` case). `mark_active` already exists in `goal.rs`.

### `core/crates/urace/tests/advance_goal_wiring.rs` (new, `test-utils` feature)

```
1. Create GoalStore in tempdir.
2. Create goal "g1" with status Pending.
3. Call mark_active("g1").
4. Call advance_goal_from_task via a minimal LoopContext::for_test.
   - task_id = "goal-g1", real_work = true
5. Assert goal "g1" status == Completed.
6. Assert MintSignal.should_mint == true.

7. Repeat with real_work = false.
8. Assert goal "g1" is NOT Completed (stub suppression).
9. Assert stub_mint_suppressed_total == 1.
```

## Acceptance criteria

```sh
cargo test -p urace --features test-utils -- advance_goal_real_work
cargo test -p urace --features test-utils -- advance_goal_stub_suppressed
cargo test  # workspace green
```

## Dependencies

Sprint 62 (LoopContext::for_test), Sprint 61 (goal lifecycle)
