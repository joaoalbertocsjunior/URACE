# Sprint 288 — CostType enum + provenance fields on CostRecord

**Date:** 2026-12-13  **Closes:** G177

`urace-cost/src/cost_type.rs` — `CostType` enum: `Inference`, `Execution`, `Settlement`, `P2PRouting`, `Overhead`; derives `Serialize`, `Deserialize`, `Display`, `Default` (`Default` → `Inference` for backward compat on old JSONL records).

`CostRecord` gains: `#[serde(default)] cost_type: CostType`, `#[serde(default)] executor_class: Option<ExecutorClass>`, `#[serde(default)] goal_id: Option<String>`, `#[serde(default)] authority_grant_id: Option<String>`. All `#[serde(default)]` to ensure old records in `state/cost_ledger.jsonl` deserialize without error — missing fields become `Default`.

`P2PRouting` scope: `p2p_dispatch.rs` calls to `record_call_with_baseline()` are tagged `P2PRouting`. DHT/gossip/kademlia operations are not instrumented in this sprint — that is deeper P2P-layer work deferred. `P2PRouting` will show real data from `p2p_dispatch.rs` routing decisions only. KPI queries must note this scope in display.

All `CostTracker::record_call_with_baseline()` callers updated: `work_dispatch.rs` → `Execution`; `settlement_trigger.rs` → `Settlement`; `p2p_dispatch.rs` → `P2PRouting`; LLM API calls → `Inference`.

Test: `cost_record_carries_goal_id_and_executor_class`; `old_jsonl_record_deserializes_with_defaults`.
