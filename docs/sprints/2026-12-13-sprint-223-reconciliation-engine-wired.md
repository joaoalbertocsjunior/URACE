# Sprint 223 — Wire ReconciliationEngine into work_dispatch (all paths)

**Date:** 2026-12-13  **Closes:** G169  **Status:** Done

`ReconciliationEngine::reconcile()` called on every execution result in `work_dispatch.rs` after line 433 — local, P2P, and OpenHands paths; `ReconciliationInput` constructed from result, baseline_state_id, authority_grant, evidence_records; on `ReconciliationVerdict::Reject`, record negative evidence and skip acceptance; test `reconciliation_wired` asserts stale baseline produces rejection with no UCR minted.
