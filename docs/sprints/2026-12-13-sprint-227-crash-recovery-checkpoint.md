# Sprint 227 — In-flight cycle checkpoint and daemon restart recovery

**Date:** 2026-12-13  **Closes:** G173  **Status:** Done

`work_dispatch.rs` writes `state/cycle_in_flight.json` at dispatch start (work_id, baseline_state_id, goal_id, started_at) and deletes on completion; `LoopContext::new()` reads checkpoint if present and sets `resuming_work_id: Option<WorkId>`; main cycle loop checks `resuming_work_id` and calls `collect_pending_result()` instead of fresh dispatch; test `crash_recovery` creates fresh LoopContext with checkpoint present and verifies resumption.
