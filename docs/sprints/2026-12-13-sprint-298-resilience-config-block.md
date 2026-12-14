# Sprint 298 — Circuit breaker + retry stages in config

**Date:** 2026-12-13  **Closes:** G188  **Status:** Done

`urace/src/config.rs` — `ResilienceConfig` struct: `circuit_breaker_failure_threshold: u32` (default 5), `circuit_breaker_reset_secs: u64` (default 60), `retry_rate_limit_stages_secs: Vec<u64>` (default [120,240,480]), `retry_network_error_stages_secs: Vec<u64>` (default [5,10,20,40]). Added to `RuntimeConfig` as `resilience: ResilienceConfig`. `urace/src/circuit_breaker.rs` — `CircuitBreaker::new_with_config(cfg: &ResilienceConfig)` replaces `DEFAULT_*` constants. `urace-executor/src/retry_engine.rs` — `RetryPolicy::for_class_with_config(class, cfg: &ResilienceConfig)` uses configured stage vectors. Tests: `circuit_breaker_respects_configured_threshold`, `retry_policy_uses_configured_stages`.
