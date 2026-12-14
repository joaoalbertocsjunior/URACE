# Sprint 315 — OTel bridge: provenance fields as span attributes

**Date:** 2026-12-13  **Closes:** G206  **Status:** Done

Cycle 31 (Sprints 242–245) implemented OTel-style spans via `urace/src/span_recorder.rs` — `SpanStore`, `record_lifecycle_span()`, `record_p2p_span()`, `record_settlement_span()`, `record_authority_span()`. Sprints 288–291 added provenance fields (`goal_id`, `CostType`, `TriggerChain`, `executor_class`) to cost/goal/settlement records. These two layers are disconnected — this sprint bridges them.

`urace/src/span_recorder.rs` — the `attrs: HashMap<String, String>` parameter already exists on all `record_*_span()` functions. Add helper `provenance_attrs(goal_id: Option<&str>, cost_type: Option<CostType>, executor_class: Option<ExecutorClass>, trigger_chain_depth: usize, authority_grant_id: Option<&str>) -> HashMap<String, String>` that builds the standard attribute map with keys: `urace.goal_id`, `urace.cost_type`, `urace.executor_class`, `urace.trigger_chain_depth`, `urace.authority_grant_id`.

Call sites updated in `urace/src/runtime_loop/`: `dispatch_work` → `record_lifecycle_span` with `provenance_attrs(active_goal_id, Execution, executor_class, chain_depth, grant_id)`; settlement trigger → `record_settlement_span` with `provenance_attrs(goal_id, Settlement, ExternalApi, 0, grant_id)`; intent parse → `record_lifecycle_span` with `provenance_attrs(None, Inference, LLMApi, 0, None)` and additional `urace.intent_confidence` attr.

`LoopContext` gains `active_goal_id() -> Option<&str>` accessor.

Tests: `dispatch_span_carries_goal_id`; `settlement_span_carries_authority_grant_id`; `intent_span_carries_confidence`; `provenance_attrs_helper_builds_correct_map`.
