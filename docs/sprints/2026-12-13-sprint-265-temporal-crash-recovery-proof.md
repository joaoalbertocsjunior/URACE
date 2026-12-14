# Sprint 265 — Temporal crash recovery proof

**Date:** 2026-12-13  **Closes:** G214  **Status:** Done

`tests/temporal_crash_recovery.rs` — `#[ignore]` test (requires `TEMPORAL_ENDPOINT` env): run one lifecycle cycle, kill process mid-dispatch, restart with same `temporal_endpoint`, verify Temporal resumes from last activity checkpoint without duplicate side effects; activities are idempotent via Temporal history guarantees; `temporal-proof` advisory CI job added to release-gate.yml (runs when `TEMPORAL_ENDPOINT` secret set); `cycle-37-gate` hard gate (compile-only without secret).
