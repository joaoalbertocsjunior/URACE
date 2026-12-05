# Sprint 40 — OSS Swap Tier 7: parking_lot sweep — p2p_service, feature_catalog, worker_pool

**Date:** 2026-12-05  
**Branch:** main

## Goals

Complete the parking_lot migration for the three remaining production files
where parking_lot is already a crate dependency but std::sync is still used.

1. **`urace-p2p/src/p2p_service.rs`** — routing_table (Arc<RwLock>), peers (Arc<RwLock>),
   rate_limiter (Arc<Mutex>), sybil_registry (Arc<Mutex>). The `if let Ok(mut table) = ...write()`
   patterns become unconditional (parking_lot RwLock never poisons). `.unwrap_or_else` and
   `.map().unwrap_or()` patterns on lock acquisition become direct field access.

2. **`urace-exchange/src/feature_catalog.rs`** — `dedup: Mutex<SemanticDedup>`.
   parking_lot already in Cargo.toml; std::sync::Mutex was imported directly.
   Two `.unwrap_or_else(|p| p.into_inner())` sites → `.lock()`.

3. **`urace-executor/src/worker_pool.rs`** — `PersistentWorkerPool.state: Arc<Mutex<PoolState>>`.
   parking_lot already in urace-executor Cargo.toml. Three `.expect("pool mutex poisoned")` sites
   → `.lock()` (no poison possible, the expect message is now obsolete).

## Skipped

- `runtime_loop.rs` executor_pool — pool_adapter.rs has an intentional comment
  "std::sync to match LoopContext pool type"; changing both in the same step.
- `pool_adapter.rs` — intentional std::sync, skip.
- Test-only helpers — NoOpSlashSink, TestSlashSink, MemoryAuditSink.
