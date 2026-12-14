# Sprint 292 — `urace goals trace` command

**Date:** 2026-12-13  **Closes:** G182

`urace-settlement/src/journal_reader.rs` — `SettlementJournalReader`: scans `state/settlement_records.jsonl` (and `state/settlement_*.jsonl` glob) line-by-line; `settlements_for_goal(goal_id: &str) -> Vec<SettlementRecord>` filters by `settlement_record.goal_id`. No new state type — reads existing JSONL written by `SettlementManager`. Exposed as `pub` from `urace-settlement`.

`urace-cost/src/cost_tracker.rs` — `costs_for_goal(goal_id: &str) -> Vec<CostRecord>` linear scan of `state/cost_ledger.jsonl` filtering by `goal_id` field (present after Sprint 288).

`urace/src/cli_work.rs` — `urace goals trace <goal_id>`: (1) load goal from `GoalStore`; (2) walk `trigger_chain` backward, loading each ancestor goal; (3) call `costs_for_goal(goal_id)`; (4) call `SettlementJournalReader::settlements_for_goal(goal_id)`; (5) print provenance table: trigger chain (root → this goal), cost breakdown by `CostType` and `ExecutorClass`, total USD, UCR minted, settlement records. Performance note: linear scan is acceptable for operator debugging; not intended for high-frequency use. If `state/cost_ledger.jsonl` grows large, operator should use `--limit N` flag (also added) to cap scan depth.

Test: `goal_trace_prints_trigger_chain_and_cost_breakdown`; `trace_handles_missing_ancestor_gracefully`.
