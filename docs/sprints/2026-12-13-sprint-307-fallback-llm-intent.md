# Sprint 307 — Fallback LLM endpoint for intent parsing

**Date:** 2026-12-13  **Closes:** G197  **Status:** Done

`urace/src/config.rs` / `ExecutorConfig` — `fallback_llm_endpoint: Option<String>` (OpenAI-compatible base URL, e.g. a locally-hosted model). `urace-goals/src/claude_intent_parser.rs` — parse chain: (1) Anthropic API when `ANTHROPIC_API_KEY` set; (2) `fallback_llm_endpoint` via OpenAI-compatible `/v1/chat/completions` when configured; (3) `IntentParser::parse()` heuristic last resort. Each step is timeout-bounded (10s). Fallback LLM call uses same prompt as Anthropic path; response parsed identically. Test: `intent_parser_uses_fallback_when_primary_unavailable` — mock primary fails, mock fallback succeeds; `intent_parser_heuristic_when_both_unavailable` — both fail, heuristic returns confidence=0.5.
