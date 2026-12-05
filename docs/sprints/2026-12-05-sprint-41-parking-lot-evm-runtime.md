# Sprint 41 — OSS Swap Tier 8: parking_lot — evm.rs + runtime_loop result_cache/paused_work_ids

**Date:** 2026-12-05  
**Branch:** main

## Goals

Complete the parking_lot migration for the two remaining production std::sync sites.

1. **`urace-settlement/src/evm.rs`** — `nonce_cache` and `seeded_addresses` Mutex fields in
   `EvmSettlementAdapter`. Five `.lock().unwrap_or_else(|p| p.into_inner())` sites → `.lock()`.
   This is a financial-critical path (EVM nonce management). parking_lot added to Cargo.toml.

2. **`urace/src/runtime_loop.rs`** — `result_cache: Arc<std::sync::Mutex<ResultCache>>` and
   `paused_work_ids: Arc<std::sync::Mutex<HashSet<String>>>` in `LoopContext`. Four call-site
   patterns migrated:
   - `.lock().map(|c| ...).unwrap_or(None)` → `.lock().get(...)`
   - `if let Ok(mut cache) = .lock()` → `let mut cache = .lock()`
   - `.lock().map_or(false, |p| p.contains(...))` → `.lock().contains(...)`
   - `if let Ok(mut paused) = .lock()` → `let mut paused = .lock()`
   parking_lot added to urace Cargo.toml.

## Skipped — intentional std::sync

- `executor_pool: Arc<std::sync::Mutex<ExecutorPool>>` — pool_adapter.rs has an explicit
  comment "std::sync to match LoopContext pool type"; both must change together.
- `p2p_failure_counts: Arc<tokio::sync::Mutex<...>>` — already async Mutex, correct as-is.
