# Sprint 285 — Per-class output validation

**Date:** 2026-12-13  **Closes:** G174

`urace-executor/src/output_validator.rs` — `ValidationWarning` enum defined here (Sprint 309 adds the `PossibleInjection` variant later — the enum must exist now so callers compile without change): `pub enum ValidationWarning {}` (empty until Sprint 309). Return type from day one: `validate_for_class(raw: &str, class: ExecutorClass, schema: &OutputSchema) -> Result<(Value, Vec<ValidationWarning>), ValidationError>`. Plaintext classes return `(Value::String(raw.to_string()), vec![])` — no JSON required.

Class routing: `NativeProcess` → plaintext sanitizer (strip ANSI escapes via `strip_ansi_escapes` crate, enforce 512 KB); `LLMApi` → text validator (strip null bytes, 256 KB); `AIAgent` → JSON validator (1 MB); `McpServer` → JSON validator (256 KB); `ExternalApi` → JSON validator (256 KB); `P2PPeer` → JSON validator (512 KB).

All existing callers of the old `validate_output()` migrate to `validate_for_class()` and destructure the tuple — warnings are logged to telemetry and discarded at call site until Sprint 309 populates them.

Tests: `native_process_output_accepts_plaintext`, `llm_api_output_rejects_oversized`, `ai_agent_output_requires_valid_json`, `return_type_includes_warning_vec`.
