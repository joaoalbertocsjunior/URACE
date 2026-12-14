# Sprint 324 — `CodexAdapter`: wraps existing `CodexExecutor` as AIAgent `Executor`

**Date:** 2026-12-13  **Closes:** G215  **Status:** Done

`urace-executor/src/codex_executor.rs` already exists with `CodexExecutor`, `CodexOutput`, `CodexExecutorError`, full OpenAI Chat Completions API integration, token counting, and injection scanning via `scan_output_for_injections()`. This sprint wraps it in the `Executor` trait (Sprint 322) rather than duplicating it.

`urace-executor/src/codex_adapter.rs` — `CodexAdapter` holds `CodexExecutor` and implements `Executor`: `class() -> ExecutorClass::AIAgent`; `execute(task: &TaskSpec) -> ExecutorResult` constructs the prompt from `task.description` and `task.scope`, calls `CodexExecutor::execute()`, maps `CodexOutput` to `ExecutorResult { output: ExecutorOutput::PlainText(content), cost_type: CostType::Execution, executor_class: ExecutorClass::AIAgent, tokens_used: Some(input + output tokens), latency_ms }`. On `CodexExecutorError::RateLimited`: return `Err` that maps to `UnavailabilityClass::RateLimit`. On `CodexExecutorError::MissingApiKey`: return `Err` mapping to `UnavailabilityClass::AuthFailure`.

`CodexAdapter::default_model() -> &'static str` returns `"gpt-4o"`. `ExecutorConfig` (via `urace-config`) gains `codex_model: String` (default `"gpt-4o"`), `codex_endpoint: String` (default OpenAI URL) — passed through to `CodexExecutor` at construction.

Feature-gated: `#[cfg(feature = "codex")]` — not in default features (requires `OPENAI_API_KEY`).

Capability profile (Sprint 325): CodeGeneration=0.95, CodeCompletion=0.97, QuickFix=0.95, Refactoring=0.90.

Tests: `codex_adapter_wraps_codex_executor`; `codex_adapter_maps_rate_limit_to_unavailability`; `codex_adapter_returns_correct_class`; `codex_absent_without_feature`.
