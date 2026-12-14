# Sprint 289 — Provenance fields on SavingsRecord + CreditEntry

**Date:** 2026-12-13  **Closes:** G178, G179

`urace-benchmarking/src/cost_savings.rs` — `SavingsRecord` gains: `goal_id: Option<String>`, `executor_class: Option<ExecutorClass>`, `trigger_id: Option<String>`. `urace-ledger/src/credit_ledger.rs` — credit entry JSONL payload gains `cost_type: String` (serialized `CostType`) and `trigger_chain_id: Option<String>`; `credit()` signature extended with these fields; all callers updated. `JournalEventKind::CostComparison` gains `goal_id: Option<String>`, `executor_class: Option<String>`, `cost_type: String`. Tests: `savings_record_links_to_goal`, `credit_entry_has_structured_cost_type`.
