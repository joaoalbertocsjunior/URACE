# Sprint 299 — Cycle 43 CI gate

**Date:** 2026-12-13  **Closes:** G189  **Status:** Done

`.github/workflows/release-gate.yml` — `executor-hardening-proof` job: `cargo test -p urace-executor -- timeout`; `token-budget-proof` job: `cargo test -p urace-cost -- token_budget`; `resilience-config-proof` job: `cargo test -p urace -- executor_unavailable_event circuit_breaker_config retry_config`; `cycle-43-gate` hard gate depending on unit, tier1, executor-hardening-proof, token-budget-proof, resilience-config-proof. CLAUDE.md updated: G185–G189 documented closed; Cycle 43 release gate row added.
