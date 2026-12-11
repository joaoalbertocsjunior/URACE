# Sprint 142 — Quality score validation on real code change

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Extend the real OpenHands test to retrieve `ExecutionResult`, pass it through `HeuristicQualityScorer`, and assert that actual code changes produce a score ≥ 0.5 with `lines_changed > 0`.

## Background

`HeuristicQualityScorer.score(QualityScoringInput)` returns 0.0–1.0. `ExecutionResult.diff.lines_changed` is the key field: quality scoring is proven only on synthetic inputs where this is hardcoded. This sprint subscribes to `ctx.event_bcast`, waits for a `TaskCompleted` event (up to 2 minutes), and validates both the diff and the score.

## Changes required

### `urace/tests/openhands_real.rs`

Add test `openhands_real_quality_score_code_change` (skips if env vars absent):

1. Subscribe to `ctx.event_bcast.subscribe()`.
2. Dispatch goal (from Sprint 141 setup).
3. Poll for `Event::TaskCompleted { result, .. }` with 120s timeout.
4. Assert `result.diff.lines_changed > 0`.
5. Build `QualityScoringInput { result, task: goal, context: "real-executor-test" }`.
6. Call `ctx.quality_scorer.score(&input)`.
7. Assert `score > 0.0 && score <= 1.0`.
8. Assert `score >= 0.5`.

## Acceptance criteria

```sh
OPENHANDS_URL=http://localhost:3000 ANTHROPIC_API_KEY=sk-ant-... \
    cargo test -p urace --test openhands_real -- --ignored openhands_real_quality_score_code_change
```

`result.diff.lines_changed > 0`. Score in (0.0, 1.0]. Score ≥ 0.5 for a real code change.

## What this closes

`HeuristicQualityScorer` has never seen `lines_changed > 0` from a real code diff in a CI test. Quality scoring is proven only on synthetic inputs. Without this test, a change to the scorer formula or the diff parsing logic could silently produce zero scores for all real executor results.

## Dependencies

Sprint 141 (OpenHands real integration harness). `ctx.quality_scorer` and `QualityScoringInput` must be accessible from the test file.
