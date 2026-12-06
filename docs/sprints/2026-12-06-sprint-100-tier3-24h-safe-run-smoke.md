# Sprint 100 — Tier 3 smoke test: 24h safe-mode run simulation

**Date:** 2026-12-06
**Status:** Planned

## Goal

A simulation test runs 100 compressed cycles (each cycle = 1 real second) with safe mode active and asserts: total spend stays within the daily budget, no goal exceeds `max_passes`, the heartbeat file is updated, and no panics occur.

## Background

Sprints 92–99 add safe mode, daily budget, goal pass limits, heartbeat, and audit CLI. No test validates that all these interact correctly over a simulated long run.

The cycle interval is `runtime_workflow.interval_seconds`. Setting it to `0` or `1` for tests allows rapid simulation without real time passing.

`LoopContext::for_test` from Sprint 62 creates a minimal context. For this test, we need a full context with safe-mode config.

## Gap

No multi-cycle stress test exists that validates safe-mode invariants over time.

## Changes required

### `core/crates/urace/tests/tier3_safe_run_smoke.rs` (new, `test-utils` feature)

```
Test: safe_mode_100_cycle_simulation

1. Create LoopContext::for_test with RuntimeConfig::safe_mode().
2. Set runtime_workflow.interval_seconds = 0.
3. Set auto_goals.max_passes = 3.
4. Set resources.max_total_usd = 0.01.
5. Run 100 cycles: for _ in 0..100 { run_one_cycle(&ctx).await.unwrap(); }
6. Assert ctx.credit_ledger.balance("daemon") >= 0 (no negative balance).
7. Assert ctx.cost_ledger.total_cost_usd_all_scopes() <= 0.01 (budget not exceeded).
8. Assert no goal has pass_count > 3.
9. Assert heartbeat file was written.
10. Assert audit ledger has at least one entry.
11. Assert no test panicked (implicit — test runner catches panics).
```

### CI workflow

```yaml
- name: Tier 3 safe-run smoke test
  run: cargo test -p urace --features test-utils -- tier3_safe_run_smoke
  timeout-minutes: 5
```

## Acceptance criteria

```sh
cargo test -p urace --features test-utils -- safe_mode_100_cycle_simulation
# passes in < 30s: 100 cycles, all invariants satisfied

cargo test  # workspace green
```

This test becomes the falsifiable "Tier 3 complete" criterion.

## Dependencies

Sprints 92–99 (all Tier 3 components)
