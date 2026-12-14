# Sprint 291 — Provenance threading through settlement + reputation

**Date:** 2026-12-13  **Closes:** G181

`urace-settlement/src/settlement_manager.rs` — `SettlementRecord` gains `goal_id: Option<String>` and `trigger_chain_id: Option<String>`; `settle()` accepts and passes them from `LoopContext` current active goal. `urace-ledger/src/ledger_reputation.rs` — `update_reputation_from_outcome()` signature takes `goal_id: &str`; reputation JSONL entry gains `goal_id` field. `urace-ledger/src/ledger_reputation.rs` — `update_reputation_from_onchain_transfer()` gains `trigger_chain_id: Option<String>`. Tests: `settlement_record_links_goal_id`, `reputation_update_carries_goal_id`.
