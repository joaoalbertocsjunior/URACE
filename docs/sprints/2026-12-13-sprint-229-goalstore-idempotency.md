# Sprint 229 — GoalStore idempotency on daemon restart

**Date:** 2026-12-13  **Closes:** G175  **Status:** Done

`GoalStore::open()` deduplicates by `goal_id` during journal replay — duplicate `GOAL_CREATED` events for the same ID are silently skipped; `AutoGoalEngine` derives deterministic `goal_id` as hash(scope + title) so identical product state always produces the same ID; test `goalstore_idempotency` replays journal twice and asserts single goal in store; asserts `suggest_goals` on identical inputs produces identical IDs.
