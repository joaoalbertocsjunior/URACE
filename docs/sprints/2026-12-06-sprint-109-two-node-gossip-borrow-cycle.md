# Sprint 109 — Two-node gossip borrow cycle: Node A registers → Node B dispatches from cache

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

Prove the cross-node P2P borrow path end-to-end: Node A completes a goal and gossips the asset announcement → Node B receives the gossip, populates its `remote_asset_cache` → Node B's `dispatch_work` finds the capability in the remote cache (Sprint 107 wire) → Node B skips its executor. This is the two-node version of the full value chain, and the proof that "P2P borrowing is cheaper" is achievable at network level.

## Background

Sprint 107 wires `remote_asset_cache` into `work_dispatch`. Sprint 108 proves the full chain on a single node. This sprint proves the cross-node path using the in-process two-node setup established by Sprint 47 (`p2p_two_node_e2e`).

**Relevant code:**
- Gossip announce: `p2p_service.rs:626–766` — `handle_gossip_message()` populates `remote_asset_cache`.
- Gossip send on completion: `p2p_service.rs:337–360` — `notify_asset_registered()` sends a gossip message.
- Node setup: `urace-p2p/tests/` or `runtime_loop/mod.rs` with `full_p2p_test` feature.

**Current gap:** `notify_asset_registered()` exists in `P2PService` but is not called from `work_dispatch.rs` or `cycle.rs` after a goal completes with `p2p_sell_enabled`. The gossip fire-on-completion must be wired alongside this test.

## Changes required

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

After `asset_registry.register()` succeeds (lines 820–843 and 1076–1099), call `notify_asset_registered()` on the P2P service when available:

```rust
if let Some(ref svc_mutex) = ctx.p2p_service {
    if let Ok(mut svc) = svc_mutex.try_lock() {
        let _ = svc.notify_asset_registered(&tag, &feature_id, "daemon");
    }
}
```

This is the missing call that makes Node A announce its completed feature to peers via gossip.

### `core/crates/urace/src/runtime_loop/mod.rs` (or `urace-p2p/tests/`)

Add test `two_node_gossip_borrow_cycle` gated by `#[cfg(feature = "full_p2p_test")]`:

```
Setup:
  - Two in-process LoopContext instances (Node A, Node B) with separate state dirs.
  - Both have p2p_sell_enabled = true.
  - Node A has MockOpenHandsServer; Node B has NO executor URL.
  - Node A and Node B share a connected P2PService (in-process, loopback transport).

Step 1 (Node A):
  - Node A runs dispatch_work() with quality = 0.9 → goal completes → asset registered.
  - After completion, work_dispatch calls svc.notify_asset_registered("code", "feature-a1", "daemon").

Step 2 (gossip propagation):
  - Wait for Node B's P2PService to receive and handle the gossip message.
  - Assert: Node B remote_asset_cache contains ("code" → ("feature-a1", "node-a-peer-id")).

Step 3 (Node B dispatch):
  - Node B runs dispatch_work() with the same "code" capability task.
  - Assert: p2p_routing_counters.cache_hits == 1 on Node B.
  - Assert: No executor call on Node B (no openhands URL, would have errored).
  - Assert: Node B goal_store has ≥ 1 Completed goal.
  - Assert: SavingsStack cache_hit recorded in Node B's savings JSONL.
```

### `.github/workflows/release-gate.yml`

Add step under Tier 2:
```yaml
- name: Tier 2 - Two-node gossip borrow cycle
  run: cargo test -p urace --features test-utils,openhands,full_p2p_test -- two_node_gossip_borrow_cycle
  working-directory: core
  timeout-minutes: 5
```

## Acceptance criteria

```sh
cargo test -p urace --features test-utils,openhands,full_p2p_test -- two_node_gossip_borrow_cycle
```

Passes. Node B shows `cache_hits = 1` and no executor invocation.

```sh
cargo test --workspace
```

Still green.

## Why this is not a rabbit hole

This test closes the cross-node borrow path claim. Without it, P2P cost savings exist in one-node theory only. This is the minimum proof that the protocol actually routes work between nodes.

## Dependencies

Sprint 107 (remote_asset_cache dispatch wire), Sprint 88 (gossip asset announcement), Sprint 47 (two-node P2P test setup)
