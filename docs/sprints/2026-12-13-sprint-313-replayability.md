# Sprint 313 — Journal-driven replayability

**Date:** 2026-12-13  **Closes:** G204  **Status:** Done

`urace-ledger/src/replay.rs` — `JournalReplayer`: reads all JSONL state files (`cost_ledger.jsonl`, `goals.jsonl`, journal entries, `settlement_records.jsonl`, `reputation.jsonl`, `token_usage.jsonl`) in timestamp order; builds `SystemStateSnapshot { at_unix: u64, goal_counts: BTreeMap<GoalStatus, usize>, total_cost_usd: f64, total_ucr_minted: u64, active_executor_classes: Vec<ExecutorClass>, settlement_count: usize }` for each second-boundary in the requested epoch range.

`replay_range(from_unix: u64, to_unix: u64) -> Vec<SystemStateSnapshot>` — returns one snapshot per minute (configurable granularity, default 60s). Sparse: only emits a snapshot when at least one event falls in the window.

`urace/src/cli_runtime.rs` — `urace replay --from <rfc3339-or-unix> --to <rfc3339-or-unix> [--granularity <secs>]` prints a timeline table: timestamp | goals (pending/accepted/failed) | cost USD | UCR minted | active executor classes. Useful for post-incident review and regulatory audit.

`state_reader.rs` gains `schema_version()` check before replay (see Sprint 320).

Tests: `replay_range_produces_ordered_snapshots`; `snapshot_reflects_goal_state_changes`; `replay_handles_sparse_journal_gracefully`.
