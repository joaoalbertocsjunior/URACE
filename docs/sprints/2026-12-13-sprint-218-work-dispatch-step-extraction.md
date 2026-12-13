# Sprint 218 — work_dispatch.rs Step extraction + Cycle 25 CI gate

**Date:** 2026-12-13
**Cycle:** 25 — DRY/KISS Refactor
**Status:** ✅ Done

## Goal

Bring `work_dispatch.rs` under 650 lines by extracting the OpenHands execution path and duplicate asset-registration logic to a new `openhands_dispatch.rs` module. Remove the dead `is_peer_circuit_open` duplicate that was copy-pasted from `p2p_dispatch.rs`.

## What was built

- `runtime_loop/openhands_dispatch.rs` — `dispatch_via_openhands()` + `register_accepted_asset()` extracted
- `work_dispatch.rs`: 885 → 616 lines (30% reduction)
- `requeue_goal_below_threshold` made `pub(crate)` for cross-module call from `openhands_dispatch`
- Dead duplicate `is_peer_circuit_open` removed from `work_dispatch.rs`
- Cycle 25 CI gate: `append-store-proof`, `text-extractor-proof`, `work-dispatch-size-proof`, `cycle-25-gate` jobs

## Verification

```sh
wc -l core/crates/urace/src/runtime_loop/work_dispatch.rs  # 616 (< 650)
cargo build -p urace  # Finished, 0 errors
```
