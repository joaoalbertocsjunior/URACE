# Sprint 231 — Goal provenance journal events

**Date:** 2026-12-13  **Closes:** G177  **Status:** Done

Two new `AuditKind` variants in `urace-audit-types/src/lib.rs`: `GoalCreatedByIntent { goal_id, intent_id, intent_text, authority_grant_id, created_by }` and `GoalAcceptedByEvidence { goal_id, evidence_record_ids, accepted_state_contribution_id, quality_score }`; `goal_store.add_goal()` emits `GoalCreatedByIntent` when `intent_id` present; `work_dispatch.rs` emits `GoalAcceptedByEvidence` after `accept_candidate()` succeeds; test `goal_provenance_journal` verifies both events written to HMAC-chained journal.
