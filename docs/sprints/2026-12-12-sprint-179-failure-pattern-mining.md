# Sprint 179 — Failure-pattern mining

**Date:** 2026-12-12
**Status:** ✅ Done

## Goal

When a goal scope fails N consecutive times (default N=3), `FailurePatternDetector` in `urace-goals/src/failure_detector.rs` automatically creates a `"Investigate repeated failures in scope: {scope}"` meta-goal with higher priority (70). Failure count is tracked per scope in a `DashMap<String, u32>`; reset on success. The meta-goal is §62z-gated before insertion. This prevents silent degradation loops where repeated executor failures are reported but never escalated.

## Background

- `urace/src/runtime_loop/cycle.rs` — task failure path; failures reported but not counted per scope
- `urace-goals/src/` — `GoalStore` and `AutoGoalEngine`; no failure-escalation logic
- `urace-authority/src/authority.rs` — §62z gate required for new goal creation
- `urace/tests/` — failure mining test file absent

## Changes required

### New file: `urace-goals/src/failure_detector.rs`

`FailurePatternDetector` struct with:
- `counts: DashMap<String, u32>` — per-scope consecutive failure count
- `threshold: u32` — default 3; configurable via `FailurePatternDetector::with_threshold(n)`
- `record_failure(scope: &str) -> Option<GoalSuggestion>` — increments count; returns `Some(suggestion)` when count reaches threshold, then resets count to avoid duplicate meta-goals
- `record_success(scope: &str)` — resets count to 0

`GoalSuggestion` imported from `outcome_miner.rs` (Sprint 178) or defined here if that module is not yet available; either is acceptable.

### `urace/src/runtime_loop/cycle.rs`

After a task failure:
1. Call `failure_detector.record_failure(&scope)`
2. If `Some(suggestion)` returned, call `AutoGoalEngine::suggest_from_outcomes(vec![suggestion], ...)` with §62z gate

After a task success:
1. Call `failure_detector.record_success(&scope)`

`FailurePatternDetector` is owned by `LoopContext` and shared via `Arc`.

### `urace/tests/failure_mining.rs`

New test file. Test `consecutive_failures_create_debug_goal`: build a `LoopContext` in test mode; call `record_failure("executor")` three times; assert `GoalStore` contains a goal with title matching `"Investigate repeated failures in scope: executor"`.

## Acceptance criteria

```sh
cargo test -p urace --test failure_mining -- consecutive_failures_create_debug_goal
```

## What this closes

G129 — repeated failures on a scope never create debug goals; operators must notice degradation manually from telemetry rather than having the system self-diagnose.

## Dependencies

Sprint 178
