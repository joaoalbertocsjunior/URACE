# Sprint 77 — Two-node in-process integration test

**Date:** 2026-12-06
**Status:** Planned

## Goal

A single `cargo test` starts two full `P2PService` nodes in-process (real UDP sockets, `127.0.0.1:0`), runs a complete borrow cycle — bid request, borrow execution, UCR transfer — and asserts both nodes' ledgers reflect the correct final state.

## Background

Sprint 47 added `p2p_two_node.rs` which uses pre-seeded synthetic bids. Sprint 55 added `real_p2p_savings.rs` which uses real UDP but synthetic routing decisions. Sprints 74–76 add the real bid/execute/pay protocol.

This sprint combines all three into a full two-node test using actual `P2PService::start_async` with real UDP, real bid exchange, real execution on Node B, and real UCR credit messages.

The `LoopContext::for_test` from Sprint 62 provides a minimal runtime context. Each node needs its own `LoopContext`.

## Gap

No test verifies the full chain: A routing request → B bid response → A dispatch to B → B executes → B sends LedgerCredit → A's ledger debited + B's ledger credited + A's goal advances.

## Changes required

### `core/crates/urace-p2p/tests/two_node_full.rs` (new, feature `full_p2p_test`)

```
Test: two_node_full_borrow_cycle

1. Create tempdir_a, tempdir_b.
2. Start P2PService A on port_a = 0 (OS-assigned).
3. Start P2PService B on port_b = 0, bootstrap to A.
4. Wait for A.peer_count() >= 1 (B visible to A).
5. Register one asset in B's AssetRegistry (capability = "planning", fingerprint = "abc").
6. Build a minimal task "goal-node-a-goal-1" with capability "planning".
7. Call A.task_router.route_with_cost_check("node-a-goal-1", "planning", 0.01, "claude-sonnet-4-6", 500, 0).await.
8. Assert RoutingDecision::Borrow { peer } where peer.peer_id == B.peer_id.
9. Dispatch via TaskExecutionRpc to B.
10. Assert RemoteExecutionResult.success == true.
11. Assert B.credit_ledger.balance("daemon") > 0 (LedgerCredit received and applied).
12. Assert A.credit_ledger.balance("daemon") < initial_a_balance (debit applied).
```

### `core/crates/urace-p2p/Cargo.toml`

Add feature:
```toml
[features]
full_p2p_test = []
```

## Acceptance criteria

```sh
cargo test -p urace-p2p --features full_p2p_test -- two_node_full_borrow_cycle
# passes: routing, execution, and payment all complete correctly

cargo test  # workspace green
```

## Dependencies

Sprints 74–76 (bid protocol, borrow execution, UCR transfer)
