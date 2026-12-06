# Sprint 64 — OpenHands real execution integration test (live stub)

**Date:** 2026-12-06
**Status:** ✅ Done

## Goal

The full OpenHands execution path in `work_dispatch.rs` is covered by an integration test that uses the stub server added in Sprint 56 (`urace-executor/tests/openhands_stub.rs`). The test verifies that quality scoring, accepted-state registration, goal advancement, and cost recording all fire correctly for an OpenHands-sourced result.

## Background

Sprint 56 added `openhands_stub.rs` which tests `OpenHandsAdapter::submit` → `collect` in isolation. The runtime loop path (`work_dispatch.rs:574–696`) adds:
- `BudgetReservationStore::reserve` / `reconcile`
- `QualityScorer::score`
- `AcceptedStateStore::register_candidate` → `attempt_single_node_acceptance`
- `advance_goal_from_task` → `GoalStore::complete` → `MintSignal`
- `CostLedger::record_call_with_baseline`

None of these are exercised by the Sprint 56 stub test — it only validates adapter-level HTTP round-trip.

`ctx.openhands_adapter` is `Option<Arc<OpenHandsAdapter>>` (mod.rs:198). The `OpenHandsAdapter` is feature-gated by the `openhands` Cargo feature. To inject it in tests, a minimal `LoopContext` builder is needed.

## Gap

1. No test covers the OpenHands path in `dispatch_work`.
2. No test verifies that `advance_goal_from_task` fires for OpenHands results.
3. No test verifies that `BudgetReservationStore::reconcile` runs after OpenHands completes.
4. No `LoopContext` test builder exists; constructing one requires all 20+ fields.

## Changes required

### `core/crates/urace/src/runtime_loop/mod.rs`

Add `LoopContext::for_test(root: PathBuf, config: RuntimeConfig) -> anyhow::Result<Self>`:
- Same as `LoopContext::new` but opens all journals in the given tempdir.
- Accepts an `Option<Arc<OpenHandsAdapter>>` parameter for injection.
- Skips the settlement fingerprint guard (or uses a temp path).

This builder is `#[cfg(test)]` only, behind a `test-utils` feature.

### `core/crates/urace/tests/openhands_dispatch.rs` (new, feature `openhands,test-utils`)

```
1. Start stub server (re-use `start_stub_server` from openhands_stub.rs — move it to mock_openhands_server.rs in urace-executor).
2. Build LoopContext::for_test with openhands_adapter set to the stub URL.
3. Create a goal "oh-goal-1" in GoalStore.
4. Post task "goal-oh-goal-1" to work_market.
5. Call dispatch_work(&ctx).await.
6. Assert goal "oh-goal-1" is now Completed in GoalStore.
7. Assert credit_ledger.balance("daemon") > 0 (mint fired).
8. Assert cost_ledger.records() has one entry with model="openhands".
```

### `core/crates/urace/Cargo.toml`

Add feature:
```toml
[features]
test-utils = ["urace-executor/test-utils"]
```

## Acceptance criteria

```sh
cargo test -p urace --features openhands,test-utils -- openhands_dispatch
# passes: stub receives request, goal completes, UCR minted

cargo test  # workspace green
```

## Dependencies

Sprint 56 (OpenHands stub server), Sprint 62 (LoopContext for_test pattern)
