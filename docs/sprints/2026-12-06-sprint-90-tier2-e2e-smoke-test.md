# Sprint 90 — Tier 2 end-to-end smoke test: two nodes, full borrow cycle

**Date:** 2026-12-06
**Status:** Planned

## Goal

A single `cargo test` starts two full URACE nodes in-process, runs a complete P2P borrow cycle with competitive bidding, verifies UCR transferred, and asserts both ledgers are consistent. This is the Tier 2 CI smoke gate.

## Background

Sprints 72–89 close all Tier 2 component gaps. This sprint assembles them into the definitive two-node smoke test.

The test should exercise:
1. Node A seeding one goal.
2. Node B advertising `executor` capability with 50% discount.
3. A's routing selects B.
4. B executes and returns result with sandbox_hash.
5. A's evidence pipeline accepts the result.
6. UCR transferred: A debited, B credited.
7. A's goal advances to Completed.
8. A's `AssetRegistry` registers the result (via Sprint 72).
9. B's `AssetRegistry` records a usage earn (Sprint 83).

## Gap

No single test covers all 9 steps above.

## Changes required

### `core/crates/urace/tests/tier2_e2e_smoke.rs` (new, `test-utils,openhands,full_p2p_test` features)

```
Test: tier2_two_node_full_borrow_cycle

1. Create tempdirs for Node A and Node B.
2. Start P2PService A and B on real UDP ports.
3. Bootstrap B to A.
4. Register one asset in B's AssetRegistry (capability "planning").
5. Set p2p_sell_enabled=true for B.
6. Build LoopContext A with:
   - p2p_service pointing at A's P2PService.
   - p2p_borrow_enabled=true.
   - goal "goal-tier2-1" with capability "planning".
7. Call run_one_cycle(&ctx_a).await.
8. Assert ctx_a.goal_store.find("tier2-1").status == Completed.
9. Assert ctx_a.credit_ledger.balance("daemon") < initial_a (debit applied).
10. Assert ctx_b.credit_ledger.balance("daemon") > 0 (credit received).
11. Assert ctx_a.asset_registry.find_by_capability("planning").len() >= 1.
12. Assert ctx_b.asset_registry.find_by_capability("planning")[0].total_uses == 1.
13. Assert ctx_a.cost_ledger.records().last().unwrap().model == "p2p_borrow".
```

### CI workflow

```yaml
- name: Tier 2 E2E smoke test
  run: cargo test -p urace --features test-utils,openhands,full_p2p_test -- tier2_e2e_smoke
```

## Acceptance criteria

```sh
cargo test -p urace --features test-utils,openhands,full_p2p_test -- tier2_two_node_full_borrow_cycle
# passes: all 13 assertions green

cargo test  # workspace green
```

## Dependencies

Sprints 72–89 (all Tier 2 components)
