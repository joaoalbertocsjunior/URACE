# Sprint 45 — Loop decompose: cycle orchestration + P2P routing

**Date:** 2026-12-05  
**Branch:** main

## Goal

Second phase of G5 (god-file reduction): extract cycle orchestration and P2P routing
from `runtime_loop/mod.rs` into focused submodules, and promote shared helper
visibility from `pub(super)` → `pub(crate)` where sibling modules need them.

## Changes

### `src/runtime_loop/cycle.rs` (new — 687 lines)

Extracted `run_one_cycle` and all cycle-scoped helpers:
- `run_one_cycle` — the per-cycle orchestration entry point
- `poll_sources`, `check_intent_mismatch`, `run_auto_plan`
- `expire_stale_tasks`, `check_stuck_goals`, `derive_work_from_goals`
- `emit_telemetry`, `run_improvement_step`, `snapshot_metrics`, `goal_score_delta`

Calls `dispatch_work` from `work_dispatch.rs` and `handle_mint_signal` from
`settlement_trigger.rs` via `super::` path imports.

### `src/runtime_loop/p2p_routing.rs` (new — 180 lines)

Extracted standalone task inbox handling:
- `read_jsonl_lines` — JSONL file reader
- `process_task_inbox` — §62z-gated inbox processor (task_inbox.jsonl → task_results.jsonl)

### Visibility upgrades

All shared helpers promoted from `pub(super)` to `pub(crate)` so sibling modules
can reach them without circular dependencies:
- `fetch_agents_md`, `attempt_single_node_acceptance`, `advance_goal_from_task` (mod.rs)
- `append_savings_record`, `utc_now`, `recover_stuck_goals` (mod.rs)
- `dispatch_work` (work_dispatch.rs)
- `handle_mint_signal` (settlement_trigger.rs)
- `process_task_inbox` (p2p_routing.rs)

### mod.rs after extraction

2,808 → 1,962 lines (−846 lines, −30%).  
Retains: `LoopContext` struct + impl, `run_loop`, status types, shared helpers.

## Result

`mod.rs`: 1,962 lines (down from 3,774 at sprint 44 start — total −48%).  
226 tests pass, no behavioral changes.
