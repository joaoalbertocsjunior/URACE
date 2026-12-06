# Sprint 75 — Borrow execution: deliver cached result to borrower

**Date:** 2026-12-06
**Status:** Planned

## Goal

When Node A borrows a task from Node B via `TaskExecutionRpc`, Node B actually serves the result from its `AssetRegistry` or executes the task with its local executor. The result is delivered back to A with a `sandbox_hash` for evidence admissibility.

## Background

`TaskExecutionRpc` in `core/crates/urace-p2p/src/task_execution_rpc.rs` is used in `work_dispatch.rs:296`. It calls `rpc.dispatch_to_peer(&peer, params).await`.

The `P2PService` inbound loop handles `KademliaMessage` variants. When a `TaskExecutionRequest` message arrives at Node B, the current handling is unknown — it needs to be read.

Node B needs to:
1. Check its local `AssetRegistry` for a cached result matching the task capability.
2. If found: return the cached result.
3. If not found: execute via its local executor pool and return the result.

The result type `RemoteExecutionResult` returned by `dispatch_to_peer` has fields `success: bool`, `output: Option<String>`, `tokens_used: Option<u64>`, `sandbox_hash: Option<String>`.

## Gap

1. No code on Node B handles `TaskExecutionRequest` — the serve side is a stub.
2. Node B does not check its `AssetRegistry` before executing.
3. `sandbox_hash` is not computed — it is `None` in all current code paths.
4. No test covers the full borrow-execute-deliver cycle.

## Changes required

### `core/crates/urace-p2p/src/task_execution_rpc.rs`

Read the full file. If `TaskExecutionRequest` handling is missing or stubbed, add:

`TaskExecutionRpc::serve_request(params: ServeParams, registry: Option<&AssetRegistry>, pool: Option<&ExecutorPool>) -> RemoteExecutionResult`:
- Check `registry.find_by_capability_fresh(params.scope, 86400.0)`.
- If cached: return `RemoteExecutionResult { success: true, output: Some(cached.fingerprint), sandbox_hash: Some(compute_hash(&cached.fingerprint)), tokens_used: Some(0) }`.
- If not cached: submit to `pool` with `params.code`, collect result, compute `sandbox_hash = output_hash(&output)` using `urace_executor::output_hash`.
- Return result.

### `core/crates/urace-p2p/src/p2p_service.rs`

Wire `TaskExecutionRequest` inbound handling to `TaskExecutionRpc::serve_request`, passing the service's `asset_registry` (needs to be added to `P2PService` struct) and local `executor_pool`.

### `core/crates/urace-p2p/tests/borrow_deliver.rs` (new)

```
1. Start two P2PService nodes A and B.
2. Register an asset in B's AssetRegistry with capability "planning".
3. A dispatches to B via TaskExecutionRpc::dispatch_to_peer.
4. Assert RemoteExecutionResult.success == true.
5. Assert sandbox_hash is Some(_).
6. Assert B's asset_registry.find_by_capability("planning") total_uses == 1.
```

## Acceptance criteria

```sh
cargo test -p urace-p2p -- borrow_deliver_from_cache
cargo test -p urace-p2p -- borrow_deliver_via_executor
cargo test  # workspace green
```

## Dependencies

Sprint 72 (asset registry), Sprint 74 (bid protocol), Sprint 73 (routing search)
