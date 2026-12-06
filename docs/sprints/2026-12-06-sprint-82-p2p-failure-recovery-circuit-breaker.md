# Sprint 82 — P2P failure recovery: circuit breaker per peer

**Date:** 2026-12-06
**Status:** Planned

## Goal

When a peer fails to respond to a `TaskBidRequest` or returns an error on `dispatch_to_peer`, a per-peer circuit breaker opens after 3 consecutive failures. The peer is excluded from routing until the breaker resets after 60 seconds.

## Background

`ctx.p2p_failure_counts` in `mod.rs:204` is `Arc<Mutex<HashMap<String, u32>>>`. It is incremented on P2P dispatch failure at `work_dispatch.rs:549` and reset on success at `work_dispatch.rs:319`.

`LifecycleFailureMode::ProviderNetworkOutage { provider_id, attempt }` feeds `LifecycleFailureHandler::prescribe` which returns `RetryWithBackoff` or `BackoffExceeded` (work_dispatch.rs:556).

The existing `CircuitBreaker` struct in `core/crates/urace/src/circuit_breaker.rs` is used for source providers. It is not wired to peers.

After `BackoffExceeded`, the code logs a warning but then falls through to local execution — the peer is never marked as "skip for N seconds".

## Gap

1. No per-peer circuit breaker — only a failure counter that resets on success.
2. After `BackoffExceeded`, the peer is retried on the next cycle.
3. No "peer quarantine" period: a dead peer wastes one routing attempt every cycle.
4. No `RuntimeEvent` for peer circuit-breaker state changes.

## Changes required

### `core/crates/urace/src/runtime_loop/mod.rs` — `LoopContext`

Add field:
```rust
pub p2p_circuit_breakers: Arc<Mutex<HashMap<String, (u32, std::time::Instant)>>>,
```
Maps `peer_id → (failure_count, last_failure_time)`.

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

Before `route_with_cost_check`, check circuit breaker:
```rust
let peer_id_hint = task.task_id.clone(); // placeholder until routing resolves peer
// After routing resolves, check circuit breaker for the winning peer:
if is_peer_circuit_open(ctx, &peer.peer_id) {
    debug!(peer_id = %peer.peer_id, "peer circuit breaker open — routing locally");
    // fall through to local execution
    continue;
}
```

Add `fn is_peer_circuit_open(ctx: &LoopContext, peer_id: &str) -> bool`:
- Checks `p2p_circuit_breakers`.
- Returns `true` if `failure_count >= 3` and `last_failure_time.elapsed() < Duration::from_secs(60)`.
- If elapsed >= 60s: reset the counter (half-open).

On `BackoffExceeded`, update the circuit breaker:
```rust
let mut breakers = ctx.p2p_circuit_breakers.lock().await;
let entry = breakers.entry(peer.peer_id.clone()).or_insert((0, std::time::Instant::now()));
entry.0 += 1;
entry.1 = std::time::Instant::now();
```

Emit `RuntimeEvent::PeerCircuitBreakerChanged` when state transitions.

### `core/crates/urace/src/runtime_loop/runtime_event.rs`

Add variant:
```rust
PeerCircuitBreakerChanged { peer_id: String, open: bool },
```

## Acceptance criteria

```sh
# Unit test: 3 failures open the breaker
cargo test -p urace -- peer_circuit_breaker_opens_on_failures

# Unit test: breaker resets after 60s
cargo test -p urace -- peer_circuit_breaker_resets_after_timeout

cargo test  # workspace green
```

## Dependencies

Sprint 77 (two-node integration test), Sprint 46 (backon retry)
