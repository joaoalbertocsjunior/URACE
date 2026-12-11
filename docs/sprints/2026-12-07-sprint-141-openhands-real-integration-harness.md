# Sprint 141 — Real OpenHands integration test harness

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Build the env-gated integration test infrastructure that dispatches real goals to OpenHands and validates the goal creation and retrieval path end-to-end.

## Background

All CI paths use `MockOpenHandsServer`. Real OpenHands execution has never been tested under env gating. The test harness pattern: skip gracefully if `OPENHANDS_URL` or `ANTHROPIC_API_KEY` missing; build `LoopContext` with real executor config; post goal to `GoalStore`; verify retrieval. Sprints 142–144 build result handling, quality scoring, and UCR minting on top of this foundation.

A known-fixable TODO item in `examples/demo-repo/TODO.md` (create if absent) provides the fixture goal: "Add docstring to `format_output()` in `src/utils.rs`."

## Changes required

### `examples/demo-repo/TODO.md` (create if absent)

One known-fixable task with file location, line number, and clear acceptance criteria.

### `urace/tests/openhands_real.rs` (new file)

```rust
fn should_run_real_executor() -> bool {
    env::var("OPENHANDS_URL").is_ok() && env::var("ANTHROPIC_API_KEY").is_ok()
}
```

Test `openhands_real_integration_goal_dispatch`: skips if env vars absent. Builds `RuntimeConfig` with `executor.openhands_base_url = Some(openhands_url)`. Calls `LoopContext::new(&config).await`. Creates `WorkGoal { intent: "Fix missing docstring", ... }`. Posts via `ctx.goal_store.create(goal)`. Fetches via `ctx.goal_store.fetch(&goal_id)`. Asserts `stored.intent == goal.intent`.

## Acceptance criteria

```sh
# skips gracefully
cargo test -p urace --test openhands_real
# runs with real executor
OPENHANDS_URL=http://localhost:3000 ANTHROPIC_API_KEY=sk-ant-... \
    cargo test -p urace --test openhands_real -- --ignored
```

Goal stored and fetchable. Fixture present in `examples/demo-repo/`.

## What this closes

All CI paths use `MockOpenHandsServer`. Real OpenHands execution has never been tested under env gating. The recursive improvement claim is proven in mock mode only. This sprint establishes the harness that Sprints 142–144 use to prove quality scoring, requeue, and UCR minting against a real executor.

## Dependencies

Sprint 140 (Cycle 11 release gate). Requires `LoopContext::new()` to accept `RuntimeConfig` with real executor URL.
