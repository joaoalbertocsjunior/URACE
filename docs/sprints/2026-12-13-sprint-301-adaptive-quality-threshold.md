# Sprint 301 — Adaptive quality threshold

**Date:** 2026-12-13  **Closes:** G191  **Status:** Done

`urace-goals/src/goal_learner.rs` — `observe_quality_score(scope: &str, score: f64)` appends to a per-scope ring buffer (last 50 observations) in `GoalLearner`. `auto_adjusted_quality_threshold(scope: &str) -> Option<f64>` returns `p25` of the buffer when ≥ 10 observations exist, clamped to [0.4, 0.9]. `urace/src/runtime_loop/cycle.rs` — when `auto_tune.quality_threshold` is true, calls `auto_adjusted_quality_threshold(scope)` for each dispatched goal scope and passes it to quality scoring; falls back to `config.auto_goals.quality_threshold` otherwise. `GoalLearner::persist()` serializes ring buffers to `state/goal_learner.json`. Test: `quality_threshold_adapts_to_observed_distribution`, `clamped_to_minimum_0_4`.
