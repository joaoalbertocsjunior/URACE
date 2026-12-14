# Sprint 244 — OpenTelemetry spans on governance and authority paths

**Date:** 2026-12-13  **Closes:** G190  **Status:** Done

Spans added to `auto_goals.rs`: `urace.auto_goals.suggest` with goals_proposed_count; `evidence_admissibility.rs`: `urace.evidence.evaluate` with source_type and verdict; `authority.rs`: `urace.authority.check` with scope and outcome; test `otel_spans` extended to assert governance path spans present in complete cycle run.
