# Sprint 300 — AutoTuneConfig block with per-axis toggles

**Date:** 2026-12-13  **Closes:** G190  **Status:** Done

`urace/src/config.rs` — `AutoTuneConfig` struct: `quality_threshold: bool` (default false), `stuck_goal_timeout: bool` (default false), `max_concurrent_tasks: bool` (default false), `mint_rate: bool` (default true — preserves existing behavior), `model_selection: bool` (default true — preserves AutoTuner), `market_priority_boost: bool` (default true), `auto_tuner_decay: f64` (default 0.99), `auto_tuner_prior_weight: f64` (default 10.0). Added to `RuntimeConfig` as `auto_tune: AutoTuneConfig`. `urace/src/cli.rs` — `urace configure auto-tune <axis> <enable|disable>` writes to config file. Test: `auto_tune_config_respects_per_axis_toggle`, `configure_command_persists_axis_state`.
