# Sprint 302 — Adaptive stuck_goal_timeout + max_concurrent_tasks

**Date:** 2026-12-13  **Closes:** G192  **Status:** Done

`urace-goals/src/goal_learner.rs` — `observe_completion_time_ms(scope: &str, ms: u64)` per-scope ring buffer (last 100). `auto_adjusted_stuck_timeout_secs(scope: &str) -> Option<u64>` returns `p90_ms * 1.5 / 1000` when ≥ 10 observations, floor 60s, ceiling 3600s. `urace/src/runtime_loop/loop_context.rs` — `effective_stuck_timeout_secs(scope)` picks adaptive value when `auto_tune.stuck_goal_timeout` enabled. `urace-benchmarking` — `observe_cycle_latency_ms(ms: u64)` ring buffer (last 50 cycles). `LoopContext::effective_max_concurrent_tasks()`: when `auto_tune.max_concurrent_tasks` enabled — if backlog > 10× current → +2 (max 32); if p99 cycle latency > 500ms → −1 (min 1). Tests: `stuck_timeout_adapts_to_observed_completion`, `concurrent_tasks_scales_with_backlog`, `concurrent_tasks_decreases_on_high_latency`.
