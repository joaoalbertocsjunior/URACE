# Sprint 305 — Hardcoded constants migrated to config

**Date:** 2026-12-13  **Closes:** G195  **Status:** Done

`urace/src/config.rs` / `ExecutorConfig` — `max_output_bytes: usize` (default 1_048_576); `extra_forbidden_patterns: Vec<String>` (default []); `intent_confidence_threshold: f64` (default 0.7). `urace-executor/src/output_validator.rs` — `MAX_OUTPUT_BYTES` constant replaced by `schema.max_bytes`; `FORBIDDEN_OUTPUT_PATTERNS` base list extended with `extra_forbidden_patterns` from config. `urace-goals/src/claude_intent_parser.rs` — confidence threshold reads from `ExecutorConfig.intent_confidence_threshold` (passed through `ClaudeIntentParser::parse_with_config()`). `urace/src/config.rs` / `NetworkConfig` — `max_bids_per_peer_per_window: usize` (default 100), `bid_rate_window_secs: u64` (default 60); `work_market.rs` reads these from config. Tests: `output_validator_uses_configured_max_bytes`, `bid_rate_limit_uses_config`, `intent_confidence_uses_config`.
