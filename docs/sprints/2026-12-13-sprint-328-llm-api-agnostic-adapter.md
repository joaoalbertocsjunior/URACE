# Sprint 328 — LLMApi class agnostic multi-backend adapter

**Date:** 2026-12-13  **Closes:** G219  **Status:** Done

`urace-adapters/src/llm_api.rs` (Sprint 308) created `LlmApiAdapter` for a single OpenAI-compatible endpoint. This sprint makes the LLMApi class fully agnostic with a priority chain across all registered backends.

`urace-adapters/src/llm_api_router.rs` — `LlmApiRouter` implements `Executor` with `class() = ExecutorClass::LLMApi`. Holds a priority-ordered list of `LlmBackend` variants: `AnthropicApi { model: String }` (Claude Haiku/Sonnet via Anthropic SDK); `OpenAiCompatible { endpoint: String, model: String }` (Mesh-LLM, Codex as LLMApi, local llama.cpp server, any OpenAI-compat); `MeshLlm` (feature-gated, uses Cycle 38 Mesh-LLM adapter).

Routing: attempt backends in priority order; on `Unavailable` or `RateLimit`, circuit breaker trips that backend and try next. All backends share the same `TokenBudgetTracker`. Result includes `executor_class: LLMApi` and which backend was used (`agent_id` = backend name).

`ExecutorConfig` gains `llm_api_backends: Vec<LlmBackendConfig>` (default: `[{ type: "anthropic", model: "claude-haiku-4-5-20251001" }]`). Operators can add Mesh-LLM or local endpoints.

`ClaudeIntentParser` (Sprint 307) is refactored to use `LlmApiRouter` instead of direct API calls — the fallback chain (Anthropic → fallback endpoint → heuristic) becomes: `LlmApiRouter` → heuristic. Simpler and reuses circuit breaker/retry.

Tests: `llm_router_uses_first_available_backend`; `llm_router_falls_back_on_unavailable`; `intent_parser_uses_llm_router`; `mesh_llm_included_when_feature_enabled`.
