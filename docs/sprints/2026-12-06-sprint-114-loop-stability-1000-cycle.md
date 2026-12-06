# Sprint 114 — Loop stability: 1000-cycle memory and handle audit

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

Before releasing URACE to OSS users, verify that the runtime loop does not leak memory or file handles over a long run. `safe_mode_100_cycle_simulation` (Sprint 100) proves 100 cycles. This sprint extends to 1000 cycles and asserts stable memory footprint, no unclosed journal handles, and no accumulation of stuck tasks.

## Background

Existing: `safe_mode_100_cycle_simulation` in `core/crates/urace/tests/tier3_safe_run_smoke.rs` — 100 cycles, budget and pass-count assertions.

Gap: 100 cycles is too short to surface handle leaks or unbounded state growth. JSONL journals append indefinitely; `work_market` state can accumulate stale entries if cleanup is missed.

## Changes required

- New test `stability_1000_cycles` in `core/crates/urace/tests/` or `runtime_loop/mod.rs`.
- Use stub planner + no executor (pure logic, no I/O).
- After 1000 cycles: assert heap/RSS not grown by more than 2× initial, work_market has 0 stuck tasks, no unclosed journal error logged.
- Add to `release-gate.yml` Tier 3 (timeout 15 min).

## Acceptance criteria

```sh
cargo test -p urace --features test-utils -- stability_1000_cycles
```

Passes within 15 min. No panics, no memory growth alert.

## Dependencies

Sprint 100 (safe_mode_100_cycle_simulation baseline)
