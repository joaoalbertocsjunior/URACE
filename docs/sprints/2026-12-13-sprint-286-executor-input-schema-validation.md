# Sprint 286 — Executor input schema validation at dispatch boundary

**Date:** 2026-12-13  **Closes:** G175

`urace-executor/src/input_validator.rs` — `validate_task_spec(spec: &TaskSpec, class: ExecutorClass) -> Result<(), InputValidationError>` checks: required fields present (goal_id, task_id, scope); scope is non-empty and ≤ 128 chars; title is ≤ 512 chars and contains no null bytes; description is ≤ 8 KB. For `NativeProcess` class: strip shell metacharacters (`|`, `;`, `&`, `` ` ``, `$`) from title and scope before they reach `NativeTask` construction — if any were present, emit `InputSanitized` warning to telemetry. Called in `work_dispatch.rs` before routing to any executor. Tests: `malformed_task_spec_missing_goal_id_rejected`, `goal_title_metacharacters_stripped_for_native_class`.
