# Sprint 294 — Cycle 42 CI gate

**Date:** 2026-12-13  **Closes:** G184

`.github/workflows/release-gate.yml` — `cost-provenance-proof` job: `cargo test -p urace-cost -- cost_type provenance`; `goal-provenance-proof` job: `cargo test -p urace-goals -- trigger_chain market_signal`; `kpi-queries-proof` job: `cargo test -p urace -- goals_trace kpi_roi savings_by_class`; `cycle-42-gate` hard gate depending on unit, tier1, cost-provenance-proof, goal-provenance-proof, kpi-queries-proof. CLAUDE.md updated: G177–G184 documented closed; Cycle 42 release gate row added.
