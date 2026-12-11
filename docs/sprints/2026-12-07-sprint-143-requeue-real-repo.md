# Sprint 143 — Requeue loop on real repo (quality threshold)

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Verify that work goals are automatically requeued when quality score falls below `config.auto_goals.quality_threshold`, up to `config.auto_goals.max_passes` times.

## Background

The requeue path (`pass_count` tracking, threshold comparison, re-dispatch) has never been exercised with a real executor producing real output. The goal state machine: Pending → (score < threshold, pass < max) → Requeued → (repeat) → Completed or Rejected after max passes.

## Changes required

### `urace/tests/openhands_real.rs`

Add test `openhands_real_requeue_below_quality_threshold` (skips if env vars absent):

1. Build `RuntimeConfig` with `auto_goals.quality_threshold = 0.9` (high threshold to force requeues) and `max_passes = 3`.
2. Build `LoopContext`, post goal, run up to 3 cycles via `ctx.run_one_cycle().await`.
3. After each cycle, fetch goal state and log `pass_count`.
4. Break when `goal.state == GoalState::Completed` or `pass_count >= max_passes`.
5. Assert `pass_count > 0`.
6. Assert `pass_count <= config.auto_goals.max_passes`.

## Acceptance criteria

```sh
OPENHANDS_URL=http://localhost:3000 ANTHROPIC_API_KEY=sk-ant-... \
    cargo test -p urace --test openhands_real -- --ignored openhands_real_requeue_below_quality_threshold
```

`goal.pass_count` increments after each requeue. After `max_passes` cycles, goal does not requeue further.

## What this closes

The requeue path (`pass_count` tracking, threshold comparison, re-dispatch) has never been exercised with a real executor producing real output. Without this test, a regression in the quality threshold comparison or the pass count increment could mean goals are accepted immediately at low quality, silently defeating the iterative improvement claim.

## Dependencies

Sprint 142 (Quality score validation). Requires `ctx.run_one_cycle()` to be callable from test file.
