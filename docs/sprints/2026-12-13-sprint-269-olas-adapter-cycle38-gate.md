# Sprint 269 — Olas external service adapter + Cycle 38 CI gate

**Date:** 2026-12-13  **Closes:** G218  **Status:** Done

`urace-adapters/src/olas.rs` — `OlasExecutorAdapter` implementing `ExecutorAdapter`; `submit()` creates Olas service request via Service Manager contract, `collect()` polls Olas result registry, `cancel()` calls service termination endpoint; `olas` variant added to executor backend with `service_registry_url`; `adapters-compile-proof` always-runs CI job (`cargo build -p urace-adapters`) and `cycle-38-gate` hard gate added to release-gate.yml.
