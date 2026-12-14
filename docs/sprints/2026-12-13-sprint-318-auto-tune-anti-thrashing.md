# Sprint 318 — Auto-tune anti-thrashing: dampening, hysteresis, configurable min_observations

**Date:** 2026-12-13  **Closes:** G209  **Status:** Done

`urace-config` crate — `AutoTuneConfig` gains (all with serde defaults): `min_observations: u64` (default 10 — minimum samples before any adjustment fires); `adjustment_interval_cycles: u64` (default 50 — minimum cycles between successive adjustments of the same parameter); `change_threshold_pct: f64` (default 5.0 — adjustment only fires if new value differs > 5% from current value; prevents micro-oscillation).

`urace-goals/src/goal_learner.rs` — `GoalLearner` tracks `last_adjusted_at_cycle: BTreeMap<String, u64>` per parameter per scope. `should_adjust(param: &str, scope: &str, current_cycle: u64, cfg: &AutoTuneConfig) -> bool` returns true only if: (a) observation count ≥ `min_observations`, (b) `current_cycle - last_adjusted_at_cycle[param][scope] >= adjustment_interval_cycles`, (c) proposed new value differs from current by > `change_threshold_pct`. All three conditions must hold.

Applies to: `quality_threshold` (Sprint 301), `stuck_goal_timeout` (Sprint 302), `max_concurrent_tasks` (Sprint 302). The `mint_rate` and `model_selection` axes (continuous, session-scoped) are exempt from cycle-interval gating — they adjust smoothly per observation as before.

`GoalLearner::persist()` serializes `last_adjusted_at_cycle` to `state/goal_learner.json`.

Tests: `no_adjustment_before_min_observations`; `no_adjustment_within_interval`; `no_adjustment_below_change_threshold`; `adjustment_fires_when_all_conditions_met`.
