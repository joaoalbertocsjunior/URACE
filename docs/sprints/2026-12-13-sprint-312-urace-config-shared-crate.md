# Sprint 312 — `urace-config` shared crate

**Date:** 2026-12-13  **Closes:** G202  **Unblocks:** Sprints 298, 300, 305, 307, 308  **Status:** Done

⚠️ **EXECUTION ORDER**: This sprint must be merged immediately after Sprint 287 (Cycle 41 CI gate) and BEFORE Cycle 43 begins. Despite appearing in Cycle 46 by number, it is a hard prerequisite for Sprints 298, 300, 305, and 307. CI workflow enforces this: `cycle-43-gate` depends on `urace-config-crate-proof` (Sprint 321) but Sprint 312 CI check is added to `cycle-41-gate` as an advisory dependency so it is merged first.

New crate `core/crates/urace-config/` with no internal URACE dependencies (leaf crate). Extracts from `urace/src/config.rs` the types needed by downstream crates: `ResilienceConfig` (circuit breaker + retry stage params); `AutoTuneConfig` (per-axis bool flags, min_observations, adjustment_interval_cycles, change_threshold_pct, auto_tuner_decay, auto_tuner_prior_weight); `ExecutorParams` (connection_timeout_secs, task_timeout_secs, max_output_bytes, extra_forbidden_patterns, intent_confidence_threshold, fallback_llm_endpoint, semantic_injection_check, freeform_max_tokens_per_24h); `NetworkParams` (max_bids_per_peer_per_window, bid_rate_window_secs); `ScopeExecutorPin` (scope_pattern, executor_class, agent_id). All types: `Serialize`, `Deserialize`, `Clone`, `Debug`; all fields `#[serde(default)]`.

`urace/src/config.rs` re-exports all types from `urace-config` — public API unchanged, no callers break. `urace-executor`, `urace-goals`, `urace-work`, `urace-adapters` add `urace-config` to their `[dependencies]`. Full workspace `Cargo.toml` registers the new crate.

After this sprint: Sprints 298 (ResilienceConfig in retry engine), 300 (AutoTuneConfig in GoalLearner), 305 (NetworkParams in WorkMarket), 307 (ExecutorParams.fallback_llm_endpoint in ClaudeIntentParser), 327 (ScopeExecutorPin) all compile correctly.

Tests: `urace_config_deserializes_with_all_defaults`; `urace_re_exports_all_config_types`; `downstream_crate_compiles_with_urace_config`.
