# Sprint 232 — `urace goals trace <goal_id>` provenance command

**Date:** 2026-12-13  **Closes:** G178  **Status:** Done

`Trace { goal_id: String }` added to `GoalsCommands` in `cli.rs`; `handle_goals_trace(root, goal_id)` in `cli_metrics.rs` reads GoalStore, finds goal, scans journal for `GoalCreatedByIntent` and `GoalAcceptedByEvidence` events, finds contribution in AcceptedProductState, prints full provenance tree (created_by → intent_id → authority_grant_id → evidence_record_ids → contribution_id) or JSON with `--json`; test `goals_trace_command` creates goal with provenance, accepts it, verifies trace output contains all fields.
