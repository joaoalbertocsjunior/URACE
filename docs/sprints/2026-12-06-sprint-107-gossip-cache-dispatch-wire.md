# Sprint 107 — Wire gossip-cache lookup in work_dispatch before P2P bid routing

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

`work_dispatch.rs` already queries the local `AssetRegistry` for cache hits before dispatching to any executor. But `P2PService.remote_asset_cache` — a `DashMap<capability_tag, (feature_id, owner_peer_id)>` populated by the gossip announce path at `p2p_service.rs:766` — is never queried in dispatch. Cross-node cache borrowing is structurally unreachable at runtime even though the gossip network populates the map correctly. This sprint wires the lookup.

## Background

**Local cache hit path** (already wired, `work_dispatch.rs:261–278`):
```rust
if let Some(ref registry) = ctx.asset_registry {
    let cached = registry.find_by_capability_fresh(&capability, 86400.0);
    if !cached.is_empty() {
        let savings = SavingsStack::cache_hit();
        // ... serve from local registry, skip executor
    }
}
```

**Gossip populate path** (`p2p_service.rs:766`):
```rust
remote_asset_cache.insert(capability_tag.clone(), (feature_id.clone(), owner_peer_id.clone()));
```

`P2PService.remote_asset_cache` is `Arc<DashMap<String, (String, String)>>`. It is accessible from `LoopContext` via `ctx.p2p_service: Option<Arc<Mutex<P2PService>>>`. It is never read in `work_dispatch.rs`.

**Gap in the value chain:** The sequence "Node A completes goal → gossips asset → Node B dispatch finds remote cache entry → Node B skips executor" is architecturally designed but broken at step 3. The P2P cost savings claim depends on this path being traversable.

## Changes required

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

After the local `AssetRegistry` check (around line 278) and before the `use_p2p` block, add a remote gossip-cache lookup:

```rust
// Step 0b: remote gossip-cache lookup — serve borrowed asset before hitting P2P bid routing.
if let Some(ref svc_mutex) = ctx.p2p_service {
    if let Ok(svc) = svc_mutex.try_lock() {
        let remote_hit = svc.remote_asset_cache.get(&capability).map(|e| {
            (e.0.clone(), e.1.clone())
        });
        drop(svc);
        if let Some((feature_id, owner_peer_id)) = remote_hit {
            let savings = SavingsStack::cache_hit();
            append_savings_record(ctx, &savings).await;
            ctx.cost_ledger.record_call_with_baseline(
                "remote_asset_cache", "none", &task.task_id, "daemon",
                0, 0, 0, 0, 0.0, direct_usd, Some(&capability),
            );
            ctx.p2p_routing_counters.cache_hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::CacheHit {
                task_id: task.task_id.clone(),
                asset_id: feature_id.clone(),
            });
            debug!(
                task_id = %task.task_id,
                capability = %capability,
                feature_id = %feature_id,
                owner_peer_id = %owner_peer_id,
                "remote gossip-cache hit — skipping executor"
            );
            advance_goal_from_task(ctx, &task.task_id, true).await;
            ctx.work_market.complete_job();
            continue;
        }
    }
}
```

Use `try_lock()` to avoid blocking the dispatch loop on a potentially contended P2P service lock.

### `core/crates/urace/src/runtime_loop/mod.rs`

Add test `remote_asset_cache_lookup_skips_executor`:

```
1. Build LoopContext with p2p_sell_enabled, planner_kind = "claude", NO openhands URL.
2. Build a P2PService with an empty executor, seed remote_asset_cache with
   ("general" → ("feature-remote-1", "peer-xyz")).
3. Wire ctx.p2p_service = Some(Arc::new(Mutex::new(svc))).
4. Post a task with required_capabilities = ["general"] to work_market.
5. Run dispatch_work(&ctx).await.
6. Assert:
   - work_market.pending_task_count() == 0 (task was consumed)
   - goal_store has ≥ 1 Completed goal (advance_goal_from_task fired)
   - p2p_routing_counters.cache_hits == 1
   - No executor call occurred (no openhands URL set, so executor would have panicked/errored)
```

## Acceptance criteria

```sh
cargo test -p urace -- remote_asset_cache_lookup_skips_executor
cargo test --workspace
```

Both green. `P2PRoutingCounters.cache_hits` increments on a remote gossip-cache hit in the dispatch loop.

## Why this is not a rabbit hole

The P2P cost savings claim — "P2P borrowing is demonstrably cheaper than direct execution" — requires that the dispatch path actually reaches cached peer results. Without this wire, the gossip network populates a map that nothing reads. This is the smallest possible change that makes cross-node borrowing reachable.

## Dependencies

Sprint 88 (gossip asset announcement), Sprint 55 (P2P cost savings counters)
