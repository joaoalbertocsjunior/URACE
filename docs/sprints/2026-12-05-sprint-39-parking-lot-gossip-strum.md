# Sprint 39 — OSS Swap Tier 6: parking_lot migration + GossipMessageKind strum

**Date:** 2026-12-05  
**Branch:** main

## Goals

1. **parking_lot migration** — Replace `std::sync::Mutex`/`RwLock` with `parking_lot`
   equivalents in production code paths. `parking_lot` is already a workspace dep and
   already imported by most crates. The benefit: no lock poisoning (no `.unwrap()` on
   lock acquisition), smaller memory footprint, fair scheduling.

   Files changed:
   - `urace-p2p/src/cartel_guard.rs` — `CartelGuard` struct (production fields only)
   - `urace-p2p/src/peer_task_router.rs` — `PeerTaskRouter.replay_guard`
   - `urace-identity/src/hsm.rs` — `SoftwareHsm.keys`
   - `urace-ledger/src/acceptance_reward.rs` — `AcceptanceRewardEngine.total_issued_ucr`

   Skipped:
   - `urace-executor/src/pool_adapter.rs` — intentional std::sync to match LoopContext pool type
   - `urace-p2p/src/p2p_service.rs` routing_table/peers RwLocks — entangled `if let Ok` pattern
   - Test-only helpers (`NoOpSlashSink`, `TestSlashSink`, `MemoryAuditSink`) — test code only

2. **GossipMessageKind strum** (`urace-net-types`) — Replace 7-arm `as_str()` match with
   `strum_macros::IntoStaticStr`. Variant names are already the canonical strings (PascalCase),
   so no `serialize_all` attribute needed. Manual `FromStr` impl is kept because its error
   type is `GossipRegistryError` (not `strum::ParseError`).

## Key correctness note

`parking_lot::Mutex::lock()` returns `MutexGuard<T>` directly (no `Result`).
Every `.lock().unwrap()`, `.lock().map_err(...)`, and `.lock().unwrap_or_else(...)` call
is replaced with `.lock()` only.
