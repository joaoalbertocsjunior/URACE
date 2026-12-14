# Sprint 309 — Semantic injection detection: wire existing scanner into validate_for_class

**Date:** 2026-12-13  **Closes:** G199  **Status:** Done

`urace-executor/src/output_validator.rs` already contains `pub fn scan_output_for_injections(output: &str) -> Vec<&'static str>` at line 151 — it scans for `FORBIDDEN_OUTPUT_PATTERNS` in raw string output. This sprint does NOT create a duplicate function; it wires the existing scanner into `validate_for_class()` as a non-fatal warning path, adds SQL/LDAP patterns to the scan, and makes it configurable.

`FORBIDDEN_OUTPUT_PATTERNS` extended: add SQL keywords (`drop table`, `delete from`, `insert into`, `select * from`, `--`), LDAP patterns (`)(`, `*(`, `\00`). These extend the existing shell/exec patterns.

`ValidationWarning::PossibleInjection { patterns: Vec<String> }` variant added to the `ValidationWarning` enum (created in Sprint 285 as an empty enum, now populated). `scan_output_for_injections()` return type unchanged — callers that use it directly are unaffected.

`validate_for_class()` updated: for `AIAgent`, `P2PPeer`, `ExternalApi`, `McpServer` classes — after JSON validation succeeds, if `config.semantic_injection_check` is true, run `scan_output_for_injections()` on the JSON string representation; if patterns found, append `ValidationWarning::PossibleInjection` to the warnings vec (non-fatal, returned in the `Vec<ValidationWarning>` alongside the valid `Value`). `NativeProcess` and `LLMApi` classes already scan for forbidden patterns during their validation path — no additional scan needed.

`ExecutorParams.semantic_injection_check: bool` (default true) in `urace-config` — read in `validate_for_class()` via passed `config`.

Tests: `semantic_injection_sql_keyword_produces_warning`; `clean_json_output_no_warning`; `scan_disabled_via_config_skips_check`; `warning_does_not_cause_validation_error`.
