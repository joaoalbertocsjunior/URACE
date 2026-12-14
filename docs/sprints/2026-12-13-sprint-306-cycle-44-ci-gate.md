# Sprint 306 — Cycle 44 CI gate

**Date:** 2026-12-13  **Closes:** G196  **Status:** Done

`.github/workflows/release-gate.yml` — `auto-tune-proof` job: `cargo test -p urace -- auto_tune_config adaptive_quality adaptive_timeout market_priority`; `market-intelligence-proof` job: `cargo test -p urace-work -- market_signal`; `config-completeness-proof` job: `cargo test -p urace-executor -- output_validator_config && cargo test -p urace-work -- bid_rate_config && cargo test -p urace-goals -- intent_confidence_config`; `cycle-44-gate` hard gate depending on unit, tier1, auto-tune-proof, market-intelligence-proof, config-completeness-proof. CLAUDE.md updated: G190–G196 documented closed; Cycle 44 release gate row added.
