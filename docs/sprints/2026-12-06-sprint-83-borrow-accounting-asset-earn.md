# Sprint 83 — Borrow accounting: AssetRegistry earn on each borrow

**Date:** 2026-12-06
**Status:** Planned

## Goal

When Node A borrows a result from Node B, Node B's `AssetRegistry` records a usage earn event for the borrowed asset. The `total_uses` counter increments and `cumulative_earn_units` accumulates. This creates an auditable on-node usage history.

## Background

`AssetRegistry::record_usage_earn(feature_id, usage_peer_id, earn_units, borrow_tax_rate)` exists in `asset_registry.rs:179`. It updates `total_uses` and `cumulative_earn_units` and appends an `ASSET_EARN` journal entry.

Currently, nothing calls `record_usage_earn` after a borrow. The `TaskExecutionRpc::serve_request` path (Sprint 75) returns a result but does not update the registry.

`BORROW_TAX_RATE = 0.15` (asset_registry.rs:15) — 15% of earn units go as a protocol tax. The remaining 85% credits the owner.

## Gap

1. `serve_request` in Node B does not call `record_usage_earn` after delivering a cached result.
2. No earn event in Node B's journal for P2P borrows.
3. `total_uses` counter never increments via the P2P path.
4. No test verifies `AssetRegistry::record_usage_earn` is called after a borrow.

## Changes required

### `core/crates/urace-p2p/src/task_execution_rpc.rs`

In `TaskExecutionRpc::serve_request`, after returning a cached asset result:
```rust
if let Some(ref registry) = registry {
    let earn_units = (params.estimated_tokens / 10).max(1); // proportional to task size
    let _ = registry.record_usage_earn(
        &cached.feature_id,
        params.requester_peer_id,
        earn_units,
        None, // use default BORROW_TAX_RATE
    );
}
```

### `core/crates/urace-p2p/tests/borrow_accounting.rs` (new)

```
1. Create AssetRegistry in tempdir.
2. Register asset "feature-1" with capability "planning".
3. Call record_usage_earn("feature-1", "peer-b", 100, None).
4. Assert asset.total_uses == 1.
5. Assert asset.cumulative_earn_units == 100.
6. Close and re-open registry (replay journal).
7. Assert same values after replay.
```

### `core/crates/urace-state/tests/asset_registry_earn.rs` (new)

Same as above plus:
```
8. Create a second earn with earn_units = 200.
9. Assert cumulative == 300, total_uses == 2.
```

## Acceptance criteria

```sh
cargo test -p urace-state -- asset_registry_earn_records
cargo test -p urace-state -- asset_registry_earn_replay

cargo test  # workspace green
```

## Dependencies

Sprint 75 (borrow execution), Sprint 72 (asset registry)
