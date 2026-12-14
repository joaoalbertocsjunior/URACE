# Sprint 311 — Cycle 45 CI gate

**Date:** 2026-12-13  **Closes:** G201  **Status:** Done

`.github/workflows/release-gate.yml` — `intent-resilience-proof` job: `cargo test -p urace-goals -- fallback_llm intent_heuristic_last_resort`; `llm-api-adapter-proof` job: `cargo test -p urace-adapters -- llm_api`; `io-safety-proof` job: `cargo test -p urace-executor -- semantic_injection input_sanitizer`; `cycle-45-gate` hard gate depending on unit, tier1, intent-resilience-proof, llm-api-adapter-proof, io-safety-proof. CLAUDE.md updated: G197–G201 documented closed; Cycle 45 release gate row added.
