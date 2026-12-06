# Sprint 57 — Real planner integration test (Claude API, non-stub)

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

Prove that `AnyPlanner` reaches the real Claude API when `ANTHROPIC_API_KEY` is set, returns a non-empty plan JSON, and that the runtime loop uses it rather than the `AutoPlanner` stub.

## Background

`AnyPlanner::new_from_env` in `core/crates/urace-work/src/any_planner.rs` constructs a `ClaudeAutoPlanner` from `ANTHROPIC_API_KEY`. When the key is absent, `active_planners()` returns `[PlannerKind::Stub]` and `maybe_plan` returns `Ok(None)`. The runtime logs `"ANTHROPIC_API_KEY not set; falling back to stub"` at `core/crates/urace/src/runtime_loop/mod.rs:316`.

The cycle in `core/crates/urace/src/runtime_loop/cycle.rs:253` calls `ctx.planner.maybe_plan_with_intent(...)` or `compound_plan_with_intent` depending on provider count. Neither path is covered by an integration test that exercises a real HTTP call.

`ClaudeAutoPlanner` lives in `core/crates/urace-work/src/planner.rs`. It makes a blocking `reqwest` call to `https://api.anthropic.com`.

## Gap

No test asserts that:
1. `AnyPlanner` with a real key returns `PlannerKind::Claude` from `active_planners()`.
2. `maybe_plan` with a real key returns `Ok(Some(_))` for a minimal goal list.
3. The returned plan contains at least one task with an `"id"` field.

There is also no test verifying the `planner_kind` field on `LoopContext` is `"claude"` (not `"stub"`) when the key is set.

## Changes required

### `core/crates/urace-work/tests/planner_live.rs` (new)

Feature-gate: `#[cfg(feature = "live_planner_test")]`

```
1. Skip test immediately if `ANTHROPIC_API_KEY` env var is absent.
2. Build `AnyPlanner::new_from_env(60)`.
3. Assert `planner.active_planners()` contains `PlannerKind::Claude`.
4. Call `planner.maybe_plan(&goals, &metrics, "test", "reasoning")` with a one-element goal array.
5. Assert result is `Ok(Some(Value::Array(tasks)))` and `tasks.len() >= 1`.
6. Assert first task has an `"id"` field.
```

### `core/crates/urace-work/Cargo.toml`

Add feature flag:
```toml
[features]
live_planner_test = []
```

### `core/crates/urace/src/runtime_loop/mod.rs` (line 308–322)

Add an assertion to the existing `ClaudeAutoPlanner` check block: when the key is present, log `planner_kind = "claude"` at INFO level (already done) **and** store `"claude"` in `ctx.planner_kind`. Verify that the existing `ctx.planner_kind != "stub"` check in `work_dispatch.rs:814` actually gates minting.

No code change needed here — verify the existing gate works by reading the test below.

### `core/crates/urace/src/runtime_loop/cycle.rs`

Add a unit test `stub_planner_does_not_mint` that:
1. Creates a `LoopContext` with `planner_kind = "stub"`.
2. Calls `advance_goal_from_task` (defined in `mod.rs`) with `real_work = false`.
3. Asserts no `MintSignal` with `should_mint = true` is emitted.

## Acceptance criteria

```sh
# Live test (requires real key):
ANTHROPIC_API_KEY=sk-ant-... cargo test -p urace-work --features live_planner_test -- planner_live

# Stub gate unit test (no key needed):
cargo test -p urace -- stub_planner_does_not_mint
```

Both pass. `cargo test` (workspace) stays green.

## Dependencies

Sprint 56 (executor first-run path, `planner_kind` already on `LoopContext`)
