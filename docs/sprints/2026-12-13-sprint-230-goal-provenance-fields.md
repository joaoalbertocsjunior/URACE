# Sprint 230 — Goal struct provenance fields and journal migration

**Date:** 2026-12-13  **Closes:** G176  **Status:** Done

`Goal` struct at `urace-goals/src/goal.rs:53` gains five fields: `created_by: Option<String>`, `intent_id: Option<String>`, `parent_goal_id: Option<String>`, `evidence_record_ids: Vec<String>`, `authority_grant_id: Option<String>`; backward-compatible JSONL deserialization (missing fields default to None/empty); all goal creation paths in `auto_goals.rs` and `intent_parser.rs` set `created_by`; `work_dispatch.rs` calls `goal_store.set_evidence_records()` after acceptance; test `goal_provenance_fields` verifies all fields populated.
