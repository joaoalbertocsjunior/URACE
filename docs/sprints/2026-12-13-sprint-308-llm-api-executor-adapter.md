# Sprint 308 — LLMApi executor class live adapter

**Date:** 2026-12-13  **Closes:** G198  **Status:** Done

`urace-adapters/src/llm_api.rs` — `LlmApiAdapter` implementing the executor dispatch trait for `ExecutorClass::LLMApi`. Accepts a `TaskSpec` with `scope: "inference"` and `description` as the prompt. Calls any OpenAI-compatible endpoint (`/v1/chat/completions`) configured in `ExecutorConfig.fallback_llm_endpoint`. Returns structured `ExecutorResult` with `output` as the completion text, `cost_type: CostType::Inference`, `executor_class: ExecutorClass::LLMApi`. Used for: intent clarification escalation (when confidence < threshold and clarification_question present), capability tag matching between goal scope and market bids, outcome summarization for `OutcomeMiner`. Test: `llm_api_adapter_dispatches_inference_task`, `llm_api_adapter_returns_inference_cost_type`.
