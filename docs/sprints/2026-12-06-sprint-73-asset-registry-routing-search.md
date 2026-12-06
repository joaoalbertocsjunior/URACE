# Sprint 73 — Asset registry integrated into routing: search before executor

**Date:** 2026-12-06
**Status:** Planned

## Goal

Before dispatching a task to the executor, `dispatch_work` checks the local `AssetRegistry` for a cached result with a matching capability tag. If found, it uses the cached result directly (100% cost savings) without calling the executor or P2P router.

## Background

`dispatch_work` in `core/crates/urace/src/runtime_loop/work_dispatch.rs` currently flows:
1. Check P2P router → borrow from peer if cheaper.
2. Check OpenHands adapter → dispatch to OpenHands.
3. Fall through to local executor pool.

There is no step 0: check local asset cache. The `AssetRegistry::find_by_capability` method added in Sprint 72 enables this.

The result cache (`ctx.result_cache` in `mod.rs:175`) uses a prompt-hash key for planner dedup but is separate from the asset registry (which tracks completed work products, not plan outputs).

## Gap

1. No pre-dispatch asset cache lookup.
2. `AssetRegistry::find_by_capability` returns a list; no staleness check (time-based TTL).
3. When a cache hit is used, cost savings should be recorded as 100% via `SavingsStack::cache_hit()`.
4. No `RuntimeEvent::CacheHit` variant.

## Changes required

### `core/crates/urace-state/src/asset_registry.rs`

Add `registered_at: f64` to `Asset` (already present — verify).
Add `AssetRegistry::find_by_capability_fresh(tag: &str, max_age_secs: f64) -> Vec<Asset>` — filters by `registered_at > now - max_age_secs`.

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

At the top of the per-task loop, before the P2P routing check:
```rust
// Step 0: local asset cache lookup.
if let Some(ref registry) = ctx.asset_registry {
    let max_age = 86400.0; // 24 hours
    let cached = registry.find_by_capability_fresh(&capability, max_age);
    if !cached.is_empty() {
        // Record 100% savings.
        let savings = SavingsStack::cache_hit();
        append_savings_record(ctx, &savings).await;
        ctx.cost_ledger.record_call_with_baseline(
            "asset_cache", "none", &task.task_id, "daemon",
            0, 0, 0, 0, 0.0, direct_usd, Some(&capability),
        );
        let _ = ctx.event_bcast.send(RuntimeEvent::CacheHit {
            task_id: task.task_id.clone(),
            asset_id: cached[0].feature_id.clone(),
        });
        advance_goal_from_task(ctx, &task.task_id, true).await;
        ctx.work_market.complete_job();
        continue;
    }
}
```

### `core/crates/urace/src/runtime_loop/runtime_event.rs`

Add variant:
```rust
CacheHit { task_id: String, asset_id: String },
```

## Acceptance criteria

```sh
# Unit test: when asset_registry has matching capability, dispatch skips executor
cargo test -p urace --features test-utils -- asset_cache_hit_skips_executor

# Unit test: stale assets (beyond TTL) are not used
cargo test -p urace --features test-utils -- asset_cache_staleness_respected

cargo test  # workspace green
```

## Dependencies

Sprint 72 (asset registry capability tagging)
