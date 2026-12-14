# Sprint 239 — External signal ingestion → auto-goals from GitHub issues and CI failures

**Date:** 2026-12-13  **Closes:** G185  **Status:** Done

`urace-goals/src/signal_ingester.rs` — `ExternalSignalIngester::ingest(sources)` calls GitHub API `GET /repos/{owner}/{repo}/issues?labels=urace-goal&state=open` for GitHub sources and reads `state/ci_failures.jsonl` for CI sources; each signal produces `GoalSuggestion` with `created_by: "external_signal"` and `signal_ref`; runtime loop merges with auto_goal suggestions before GoalStore insertion; deduplication by deterministic goal_id from signal_ref; test `external_signal_ingestion` mocks GitHub API and verifies goals created.
