# Sprint 108 — Full value chain integration test: plan → requeue → accept → register → cache-hit

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

No single test currently proves the complete URACE value chain in one sequence. Individual steps are covered (`quality_threshold_requeue`, `asset_cache_hit_skips_executor`, `tier1_e2e_smoke`), but no test asserts that a goal that was requeued for low quality is later accepted, registered in the asset registry, and served from cache on the next identical dispatch. This sprint adds `full_value_chain_smoke` and adds it to the release gate.

## Background

The core value proposition requires three things to be simultaneously true:
1. The improvement loop is genuinely recursive (re-queues until quality threshold met).
2. Accepted results are registered so they can be served from cache.
3. P2P cache hits are demonstrably cheaper (savings recorded, executor skipped).

Existing tests prove each step in isolation:
- `quality_threshold_requeue` (`runtime_loop/mod.rs:2383`) — requeue fires when quality < threshold.
- `asset_registry_register_on_completion` (`runtime_loop/mod.rs:2801`) — register fires on accepted outcome.
- `asset_cache_hit_skips_executor` (`runtime_loop/mod.rs:2875`) — cache hit skips executor.

No test chains these: requeue → accept → register → second dispatch → cache hit.

## Changes required

### `core/crates/urace/src/runtime_loop/mod.rs`

Add test `full_value_chain_smoke` (after the existing `asset_cache_hit_skips_executor` test):

```
Setup:
  - LoopContext: p2p_sell_enabled = true, quality_threshold = 0.6, max_passes = 3,
    planner_kind = "claude", MockOpenHandsServer wired as executor.
  - MockOpenHandsServer returns:
      Cycle 1: quality_score = 0.4  (below threshold → requeue)
      Cycle 2: quality_score = 0.9  (above threshold → accept)
  - Capability: "code"

Cycle 1 assertion:
  - After dispatch_work(), goal_store has 0 Completed goals.
  - goal_store pass_count for the goal == 1.
  - work_market has re-posted the task.

Cycle 2 assertion:
  - After dispatch_work(), goal_store has ≥ 1 Completed goal.
  - asset_registry.find_by_capability("code") returns ≥ 1 entry.
  - feature_index has ≥ 1 entry with capability_tag = "code".
  - credit_ledger has ≥ 1 mint event.

Cycle 3 (second dispatch with same source, same capability):
  - Seed a new identical source triggering the same capability.
  - Run dispatch_work() again.
  - Assert: p2p_routing_counters.cache_hits incremented (or CacheHit event emitted).
  - Assert: MockOpenHandsServer received NO new execute call in this cycle.
  - Assert: SavingsStack cache_hit recorded in savings JSONL.
```

### `.github/workflows/release-gate.yml`

Add step under Tier 1:
```yaml
- name: Tier 1 - Full value chain smoke
  run: cargo test -p urace --features test-utils,openhands -- full_value_chain_smoke
  working-directory: core
  timeout-minutes: 5
```

### CLAUDE.md

Update release gates table:
```
| Tier 1 | `cargo test -p urace --features test-utils,openhands -- full_value_chain_smoke` | 5 min |
```

## Acceptance criteria

```sh
cargo test -p urace --features test-utils,openhands -- full_value_chain_smoke
```

Passes. The test log shows:
- Cycle 1: `requeue_goal_below_threshold` fired, pass_count = 1
- Cycle 2: goal completed, asset registered, UCR minted
- Cycle 3: `CacheHit` event emitted, no executor call

```sh
cargo test --workspace
```

Still green. `release-gate.yml` updated and parses.

## Why this is not a rabbit hole

This test is the single falsifiable proof of URACE's core claim. It proves the three things simultaneously. Without it, the claim is architecture documentation, not demonstrated behavior.

## Dependencies

Sprint 107 (gossip-cache wire optional — test uses local registry only), Sprint 71 (tier1_e2e_smoke baseline), Sprint 65 (quality threshold requeue)
