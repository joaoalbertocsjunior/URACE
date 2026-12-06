# Sprint 72 — Feature capability tagging on published results

**Date:** 2026-12-06
**Status:** Planned

## Goal

When a goal completes successfully, the result is registered in `AssetRegistry` with a capability tag derived from the goal's scope. Peers can query registered assets by capability tag. This is the publish side of the P2P sell protocol.

## Background

`AssetRegistry` in `core/crates/urace-state/src/asset_registry.rs` has `register(feature_id, creator_peer_id, canonical_fingerprint, nft_token_id)`. The `Asset` struct (line 50) has `feature_id`, `owner_peer_id`, `canonical_fingerprint`, but no `capability_tags: Vec<String>` field.

After `advance_goal_from_task` completes a goal, there is no call to `AssetRegistry::register`. The completed result exists only in the `AcceptedStateStore` and credit ledger.

`PeerTaskRouter` in `core/crates/urace-p2p/src/peer_task_router.rs` routes tasks by `required_capability` string but has no way to find locally-cached results for that capability.

The sell path (`config.capability_flags.p2p_sell_enabled`) is a boolean flag in `RuntimeConfig` but has no implementation — nothing publishes results when this flag is true.

## Gap

1. `Asset` struct has no `capability_tags` field.
2. No code path calls `AssetRegistry::register` after goal completion.
3. No index from capability → feature_id exists (needed by the borrower-search path).
4. `p2p_sell_enabled` flag is checked nowhere.

## Changes required

### `core/crates/urace-state/src/asset_registry.rs`

Add `capability_tags: Vec<String>` to `Asset` struct.

Add to `register()` signature: `capability_tags: Vec<String>`.

Add `AssetRegistry::find_by_capability(tag: &str) -> Vec<Asset>` — iterates DashMap and filters.

Update `replay()` to restore `capability_tags` from `ASSET_REGISTERED` journal entries.

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

After `advance_goal_from_task(ctx, &task.task_id, true)` succeeds (local path, OpenHands path, P2P path), if `ctx.config.capability_flags.p2p_sell_enabled`:
```rust
let capability_tag = task.required_capabilities.first()
    .cloned().unwrap_or_else(|| "general".into());
let fingerprint = result_hash.clone(); // already computed above
if let Some(ref registry) = ctx.asset_registry {
    let _ = registry.register(
        &task.task_id,
        "daemon",
        Some(&fingerprint),
        None,
        vec![capability_tag],
    );
}
```

### `core/crates/urace/src/runtime_loop/mod.rs` — `LoopContext`

Add field:
```rust
pub asset_registry: Option<Arc<AssetRegistry>>,
```
Wire it in `LoopContext::new`: when `config.capability_flags.p2p_sell_enabled`, open an `AssetRegistry` backed by `state/asset_registry.jsonl`.

## Acceptance criteria

```sh
# Unit test: register fires after goal completion with p2p_sell_enabled
cargo test -p urace --features test-utils -- asset_registry_register_on_completion

# Unit test: find_by_capability returns registered asset
cargo test -p urace-state -- find_by_capability_returns_match

cargo test  # workspace green
```

## Dependencies

Sprint 70 (advance_goal_from_task wiring), Sprint 71 (Tier 1 E2E)
