# Sprint 310 — Input sanitization per executor class

**Date:** 2026-12-13  **Closes:** G200  **Status:** Done

`urace-executor/src/input_sanitizer.rs` — `sanitize_for_class(spec: &TaskSpec, class: ExecutorClass) -> Result<TaskSpec, SanitizationError>`: `NativeProcess` — strip shell metacharacters from `title`, `scope`, `description`; `AIAgent` — truncate `description` to 8 KB, `title` to 512 chars; `LLMApi` — strip null bytes, truncate `description` to 32 KB (token budget headroom); `P2PPeer` — validate `goal_id` is a valid UUID, `scope` ≤ 64 chars; `ExternalApi` — validate `task_id` non-empty, no control characters. Called in `work_dispatch.rs` after `validate_task_spec()`, before routing. Sanitization applied to a clone — original spec untouched. Tests: `shell_metacharacters_stripped_for_native_class`, `oversized_description_truncated_for_ai_agent`, `null_bytes_stripped_for_llm_api`.
