# Sprint 61 — Goal re-queue mechanism for multi-pass improvement

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

A goal that fails quality threshold or is manually reset can be re-queued and improved in subsequent cycles. The re-queue respects a configurable `max_passes` limit to prevent infinite loops.

## Background

`GoalStore::reset_to_dormant` in `core/crates/urace-goals/src/goal.rs` exists (used by stuck-goal recovery at `cycle.rs:444`). It resets the goal back to `Pending`.

The `Goal` struct (line 53) has no `pass_count` or `max_passes` field. There is no mechanism to count how many times a goal has been re-dispatched.

Sprint 58 adds a re-queue call after quality failure. Without a pass counter, a goal could be re-queued indefinitely.

## Gap

1. `Goal` struct has no `pass_count: u32` field.
2. No `max_passes` config field in `AutoGoalsConfig`.
3. When `pass_count >= max_passes`, goal should transition to `GoalStatus::Cancelled` with a `"max_passes_reached"` journal entry, not loop forever.
4. No `MaxPassesReached` audit event.

## Changes required

### `core/crates/urace-goals/src/goal.rs`

Add to `Goal` struct:
```rust
/// Number of times this goal has been dispatched and re-queued.
#[serde(default)]
pub pass_count: u32,
```

Add method `GoalStore::increment_pass_count(goal_id: &str) -> Result<u32, GoalError>`:
- Increments `pass_count` in-memory and appends a `"GOAL_PASS_COUNT"` journal entry.
- Returns the new count.

Add method `GoalStore::cancel_max_passes(goal_id: &str) -> Result<(), GoalError>`:
- Transitions goal to `GoalStatus::Cancelled`.
- Appends `"GOAL_CANCELLED"` journal entry with `reason: "max_passes_reached"`.

### `core/crates/urace/src/config.rs`

Add to `AutoGoalsConfig`:
```rust
/// Maximum number of re-queue passes before a goal is cancelled.
/// 0 means no limit. Default: 5.
#[serde(default = "default_max_passes")]
pub max_passes: u32,
```
Add `fn default_max_passes() -> u32 { 5 }`.

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

In the re-queue branch (added in Sprint 58), before calling `reset_to_dormant`:
```rust
let pass_count = ctx.goal_store.increment_pass_count(goal_id)?;
let max_passes = ctx.config.auto_goals.max_passes;
if max_passes > 0 && pass_count >= max_passes {
    warn!(goal_id = %goal_id, pass_count, "max passes reached — cancelling goal");
    ctx.goal_store.cancel_max_passes(goal_id)?;
    let evt = AuditEvent::new(AuditKind::GoalCreated, "daemon",
        serde_json::json!({
            "event": "max_passes_reached",
            "goal_id": goal_id,
            "pass_count": pass_count,
        }));
    let _ = ctx.audit.record(evt);
} else {
    ctx.goal_store.reset_to_dormant(goal_id)?;
    debug!(goal_id = %goal_id, pass_count, "goal re-queued for another improvement pass");
}
```

## Acceptance criteria

```sh
# Unit test: goal cancelled after max_passes
cargo test -p urace-goals -- max_passes_cancels_goal

# Unit test: goal re-queued when pass_count < max_passes
cargo test -p urace-goals -- goal_requeue_increments_pass_count

# Integration test: set max_passes=2, run 3 improvement cycles, goal ends Cancelled
cargo test -p urace -- max_passes_integration

cargo test  # workspace green
```

## Dependencies

Sprint 58 (re-queue branch in work_dispatch.rs)
