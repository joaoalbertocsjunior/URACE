# Sprint 117 — Performance baseline: cycle latency floor in CI

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

No CI check currently enforces that a cycle completes within a wall-clock budget. A regression in P2P routing, journal I/O, or planner timeout could silently inflate cycle times without failing any test. This sprint adds a cycle latency measurement and a CI floor.

## Background

- `runtime_loop/cycle.rs` runs one full cycle; no timing instrumentation at the loop level.
- `LoopStatus` already tracks `cycles_completed` and `last_cycle_at` but not per-cycle duration.
- `P2PRoutingCounters` exists but has no latency fields.

## Changes required

- Add `last_cycle_duration_ms: AtomicU64` to `LoopStatus` or `LoopContext`. Set it at the start and end of each `run_cycle()` call.
- New test `cycle_latency_under_ceiling`: runs 10 cycles with stub planner + no executor; asserts `avg_cycle_duration_ms < 500`. Fast enough for CI, tight enough to catch regressions.
- Add to `release-gate.yml` Tier 3.

## Acceptance criteria

```sh
cargo test -p urace --features test-utils -- cycle_latency_under_ceiling
```

Passes. Average cycle < 500ms on CI hardware. Any future regression that inflates cycle time beyond this floor fails CI.

## Dependencies

Sprint 45 (loop decompose, cycle.rs), Sprint 100 (safe mode simulation baseline)
