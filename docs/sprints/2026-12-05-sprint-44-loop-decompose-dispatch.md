# Sprint 44 — Loop decompose: dispatch + settlement trigger

**Date:** 2026-12-05  
**Branch:** main

## Goal

First phase of G5 (god-file reduction): convert `runtime_loop.rs` from a 3,774-line
single file into a module directory and extract the two largest concerns.

## Changes

### `src/runtime_loop.rs` → `src/runtime_loop/mod.rs`

Converted the flat file to a module directory. No logic changes.

### `src/runtime_loop/work_dispatch.rs` (new — 440 lines)

Extracted `dispatch_work` (was ~835 lines in mod.rs). Contains all three execution
paths: P2P borrow, OpenHands, local pool. Called from `run_one_cycle` via
`use work_dispatch::dispatch_work`.

Helpers used from mod.rs are now `pub(super)`:
- `attempt_single_node_acceptance`
- `advance_goal_from_task`
- `append_savings_record`
- `utc_now`
- `fetch_agents_md`

### `src/runtime_loop/settlement_trigger.rs` (new — 110 lines)

Extracted `handle_mint_signal` (was ~126 lines in mod.rs). Contains the §62z-gated
UCR credit + auto-settlement path triggered after each improvement mint.

## Result

`mod.rs`: 3,774 → 2,808 lines (−966 lines, −26%).  
Both extracted files are focused single-concern modules.  
226 tests pass, no behavioral changes.
