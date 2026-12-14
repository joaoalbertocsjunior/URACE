# Sprint 268 — LangGraph executor adapter (optional)

**Date:** 2026-12-13  **Closes:** G217  **Status:** Done

`urace-adapters/src/langgraph.rs` — `LangGraphAdapter` implementing `ExecutorAdapter` for complex multi-step inner-task workflows; `submit()` calls `POST {base_url}/runs`, `status()` calls `GET /runs/{run_id}`, `collect()` calls `GET /runs/{run_id}/output`; `lang_graph` variant added to executor backend enum in `RuntimeConfig`; optional feature, disabled by default; test `langgraph_adapter` uses mock LangGraph serve and verifies submit/status/collect lifecycle.
