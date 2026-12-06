# Sprint 66 — Planner-kind stuck guard: no plan = no fake progress

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

When `AnyPlanner` returns `Ok(None)` (stub mode, interval not elapsed, or all providers failed), the runtime loop does not advance any goal, does not post work tasks, and does not emit telemetry suggesting progress was made. The cycle outcome string is `"no_plan"` rather than the misleading `"sources_polled"`.

## Background

`run_auto_plan` in `cycle.rs:185` returns early with no log when `plan_opt` is `None` (line 321). The cycle outcome is set by `poll_sources` returning `"sources_polled"` before planning even runs (cycle.rs:21–24). So a cycle with no plan produces `last_cycle_outcome = "sources_polled"` which appears normal.

`derive_work_from_goals` in `cycle.rs:454` runs regardless of whether a plan was produced. It posts tasks from Pending goals even when the planner returned None. This means work is dispatched on stub-mode cycles where the AI has not actually planned anything.

`ctx.stub_mint_suppressed_total` tracks mock suppressions but is not checked in `derive_work_from_goals`.

## Gap

1. `derive_work_from_goals` posts tasks even in stub mode.
2. Cycle outcome `"sources_polled"` is misleading when no AI plan was produced.
3. No distinction in `LoopStatus` between "ran with real AI plan" and "ran stub-only".
4. TUI and web consumers cannot tell if the loop is making real progress.

## Changes required

### `core/crates/urace/src/runtime_loop/cycle.rs`

Add a flag to `run_one_cycle` scope: `let mut had_real_plan = false;`

After the `run_auto_plan` call, set `had_real_plan = true` if `ctx.planner.active_planners()` does not equal `[PlannerKind::Stub]`.

In `derive_work_from_goals`, add guard at the top:
```rust
// Don't derive fallback work in stub mode — no AI planning occurred.
if ctx.planner_kind == "stub" {
    return;
}
```

Change `poll_sources` outcome logic: if `had_real_plan`, return `"planned"`. If `source_count > 0` but no plan, return `"sources_polled_no_plan"`. If no sources, return `"dormant"`.

### `core/crates/urace/src/runtime_loop/mod.rs`

Add to `LoopStatus`:
```rust
/// True when the last cycle had a real AI plan (not stub).
#[serde(default)]
pub last_cycle_had_real_plan: bool,
```
Populate it from the cycle return value.

### `core/crates/urace/src/main.rs` — `handle_status`

Add a line:
```
Plan:     real (claude-sonnet-4-6)   ← or: stub (no API key)
```

## Acceptance criteria

```sh
# No API key set → stub mode
unset ANTHROPIC_API_KEY
cargo test -p urace -- stub_mode_no_derive_work

# With key set → real mode allowed
ANTHROPIC_API_KEY=sk-ant-... cargo test -p urace -- real_mode_derive_work_allowed

cargo test  # workspace green
```

## Dependencies

Sprint 57 (planner integration test), Sprint 58 (quality threshold)
