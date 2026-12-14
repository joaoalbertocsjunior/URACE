# Sprint 240 — AcceptedStateResolver feedback prevents goal re-proposal

**Date:** 2026-12-13  **Closes:** G186  **Status:** Done

`AcceptedProductState` gains `rejected_contributions: Vec<RejectedContribution>` with `was_rejected(goal_id)` method; `work_dispatch.rs` calls `accepted_state.record_rejection()` on `ReconciliationVerdict::Reject`; `AutoGoalEngine::suggest_goals()` takes `accepted_state: &AcceptedProductState` and skips goals whose `goal_id` exists in accepted_contributions or recent rejected_contributions (within rejection_ttl_secs=86400); test `auto_goals_no_re_proposal` verifies no re-proposal of accepted or recently-rejected goals.
