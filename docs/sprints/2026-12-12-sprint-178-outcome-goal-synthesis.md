# Sprint 178 — Outcome-to-goal synthesis

**Date:** 2026-12-12
**Status:** ✅ Done

## Goal

After an executor completes a task, its output text is scanned for improvement hints. `OutcomeMiner` in `urace-goals/src/outcome_miner.rs` reads task output and extracts candidate goal suggestions via regex patterns (`"could improve"`, `"consider"`, `"TODO"`, `"bottleneck"`, `"slow"`). Suggestions are passed to `AutoGoalEngine::suggest_from_outcomes()` which creates low-priority goals (priority 20), §62z-gated before insertion. This closes the loop between what executors produce and what gets worked on next.

## Background

- `urace-goals/src/auto_goals.rs` — `AutoGoalEngine` creates goals from configured seeds; no outcome-driven path
- `urace/src/runtime_loop/work_dispatch.rs` — task completion path; output returned but not mined
- `urace-authority/src/authority.rs` — §62z gate needed before inserting synthesised goals
- `urace/tests/` — outcome synthesis test file absent

## Changes required

### New file: `urace-goals/src/outcome_miner.rs`

`OutcomeMiner` with `mine(output: &str) -> Vec<GoalSuggestion>`. `GoalSuggestion` carries `title: String` and `scope: String`. Regex patterns compiled once at construction via `lazy_static` or `OnceLock`. Each match produces a suggestion whose title is the matched sentence (up to 120 chars) and whose scope is derived from the same keyword-matching logic as `IntentParser`.

### `urace-goals/src/auto_goals.rs`

Add `suggest_from_outcomes(suggestions: Vec<GoalSuggestion>, authority: &Authority, goal_store: &mut GoalStore)`. For each suggestion: §62z-check with scope `"implementation"`, operation `GoalCreation`; on `AutonomouslyAuthorized` insert with priority 20 and tag `source: "outcome_miner"`. On denial, skip and log at debug level.

### `urace/src/runtime_loop/work_dispatch.rs`

After a task completes with an output string: instantiate `OutcomeMiner`, call `mine(&output)`, pass result to `suggest_from_outcomes()`. Add a feature flag `outcome_synthesis` (default on) so it can be disabled in latency-sensitive tests.

### `urace/tests/outcome_synthesis.rs`

New test file. Test `outcome_hint_creates_goal`: build a `LoopContext` in test mode; inject task output `"consider reducing cache TTL to improve latency"` through `OutcomeMiner`; assert at least one goal is created in `GoalStore` with a title containing the suggestion text.

## Acceptance criteria

```sh
cargo test -p urace --test outcome_synthesis -- outcome_hint_creates_goal
```

## What this closes

G128 — executor output never synthesises new goals; improvement hints in task results are discarded, so URACE cannot self-direct based on what executors observe.

## Dependencies

Sprint 176
