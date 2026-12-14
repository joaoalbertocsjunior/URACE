# Sprint 304 — AutoTuner decay + prior weight configurable

**Date:** 2026-12-13  **Closes:** G194  **Status:** Done

`urace-cost/src/auto_tuner.rs` — `AutoTuner::new_with_config(decay: f64, prior_weight: f64)` constructor; existing `AutoTuner::new()` calls `new_with_config(0.99, 10.0)`. `urace/src/runtime_loop/loop_context.rs` — `LoopContext` constructs `AutoTuner` via `new_with_config(config.auto_tune.auto_tuner_decay, config.auto_tune.auto_tuner_prior_weight)`. Bounded: `decay` clamped to [0.90, 0.9999]; `prior_weight` clamped to [1.0, 100.0]. Test: `auto_tuner_respects_configured_decay`, `auto_tuner_prior_weight_affects_initial_scores`.
