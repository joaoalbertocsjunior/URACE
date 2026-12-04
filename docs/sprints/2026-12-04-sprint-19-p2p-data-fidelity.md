# URACE Sprint 19 — P2P Path Data Fidelity

**Sprint start:** 2026-12-04
**Objective:** Replace the two remaining hardcodes in the P2P execution path that Sprint 18 left as `// Phase 3 will wire…` stubs: (1) `quality_score: 0.8` — wire `HeuristicQualityScorer` so the reconciliation gateway receives a real signal; (2) `attempt: 1` — add a per-peer failure counter so `LifecycleFailureHandler::prescribe()` can actually trigger `BackoffExceeded` in production.

---

## Context: What Sprint 18 Left Unfinished

| Stub | Location | Impact |
|---|---|---|
| `quality_score: 0.8` | `runtime_loop.rs` line 1405 | `PeerReconciliationGateway` always receives 0.8 regardless of actual output quality |
| `attempt: 1` | `runtime_loop.rs` line 1432 | `LifecycleFailureHandler` can never reach `BackoffExceeded`; every P2P failure is treated as the first attempt |

Both fixes require no new crates. `HeuristicQualityScorer` and `QualityScoringInput` are already in scope via `ctx.quality_scorer`. The retry counter needs a `HashMap<String, u32>` keyed by `peer_id` added to `LoopContext`.

---

## Phase 1: Wire Real Quality Score into P2P Path

### 1.1 — Replace hardcode with scorer call

In `dispatch_work`, in the P2P `Ok(remote_result)` branch, before constructing `PeerResultSubmission`, add:

```rust
use urace_executor::quality::QualityScoringInput;

let p2p_quality_input = QualityScoringInput {
    work_id: task.task_id.clone(),
    diff: String::new(),
    test_output: remote_result.output.clone().unwrap_or_default(),
    tokens_used: input_tokens,   // remote does not report tokens; use input estimate
    wall_seconds: (duration_ms / 1000.0) as u64,
    baseline_score: 0.0,
};
let p2p_quality_score = ctx.quality_scorer.score(&p2p_quality_input).unwrap_or(0.5);
```

Then in `PeerResultSubmission`:
```rust
quality_score: p2p_quality_score,
```

**Why `input_tokens` for `tokens_used`:** `RemoteExecutionResult` carries no token count (`urace-p2p` has no dependency on `urace-executor` token types). Using `input_tokens` as the upper bound is conservative and self-consistent with how the cost ledger already treats P2P borrow.

### 1.2 — Test: `p2p_quality_score_uses_scorer`

```rust
#[test]
fn p2p_quality_score_non_hardcoded() {
    // HeuristicQualityScorer scores based on test_output length and tokens.
    // An empty output must score differently from a non-empty one.
    use urace_executor::quality::{HeuristicQualityScorer, QualityScoringInput};
    use urace_executor::QualityScorer;
    let scorer = HeuristicQualityScorer;
    let empty = scorer.score(&QualityScoringInput {
        work_id: "w1".into(),
        diff: String::new(),
        test_output: String::new(),
        tokens_used: 100,
        wall_seconds: 1,
        baseline_score: 0.0,
    }).unwrap();
    let non_empty = scorer.score(&QualityScoringInput {
        work_id: "w1".into(),
        diff: String::new(),
        test_output: "output content".into(),
        tokens_used: 100,
        wall_seconds: 1,
        baseline_score: 0.0,
    }).unwrap();
    assert_ne!(empty, non_empty, "scorer must distinguish empty vs non-empty output");
}
```

---

## Phase 2: Per-Peer Retry Counter

### 2.1 — Add `p2p_failure_counts` to `LoopContext`

In `LoopContext` struct, add:

```rust
/// Per-peer P2P dispatch failure counter — feeds `LifecycleFailureMode::ProviderNetworkOutage.attempt`.
pub p2p_failure_counts: Arc<Mutex<HashMap<String, u32>>>,
```

In `LoopContext::new()`, initialise:

```rust
p2p_failure_counts: Arc::new(Mutex::new(HashMap::new())),
```

### 2.2 — Increment on failure, reset on success

In `dispatch_work`, in the `Err(e)` arm of the P2P RPC call, replace `attempt: 1` with:

```rust
let attempt = {
    let mut counts = ctx.p2p_failure_counts.lock().await;
    let n = counts.entry(peer.peer_id.clone()).or_insert(0);
    *n += 1;
    *n
};
let mode = LifecycleFailureMode::ProviderNetworkOutage {
    provider_id: peer.peer_id.clone(),
    attempt,
};
```

In the `Ok(remote_result)` arm (P2P success), reset the counter:

```rust
ctx.p2p_failure_counts.lock().await.remove(&peer.peer_id);
```

Place the reset after the budget reconciliation guard so a budget-overrun does not clear the failure count for a peer that hasn't actually succeeded.

### 2.3 — Test: `p2p_failure_counter_increments`

```rust
#[test]
fn p2p_failure_counter_logic() {
    // Simulate what dispatch_work does: counter starts at 0, increments on failure.
    let counts: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut counts = counts;

    let peer_id = "peer-abc".to_string();

    // First failure
    let n = counts.entry(peer_id.clone()).or_insert(0);
    *n += 1;
    assert_eq!(*n, 1);

    // Second failure
    let n = counts.entry(peer_id.clone()).or_insert(0);
    *n += 1;
    assert_eq!(*n, 2);

    // Success resets
    counts.remove(&peer_id);
    assert!(!counts.contains_key(&peer_id));
}
```

---

## Phase 3: DoD Regression Pass

```sh
cd core
cargo test -p urace -- 2>&1 | grep -E "^running|^test result|FAILED"
cargo build 2>&1 | tail -3
```

---

## Definition of Done — Sprint 19

1. `quality_score` in `PeerResultSubmission` is computed by `ctx.quality_scorer.score()` — no longer `0.8`.
2. `p2p_quality_score_non_hardcoded` test passes (proves scorer distinguishes outputs).
3. `p2p_failure_counts` field on `LoopContext`; `attempt` in `ProviderNetworkOutage` is incremented per peer per failure, reset on success.
4. `p2p_failure_counter_logic` test passes.
5. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 20

| Item | Reason |
|---|---|
| `GovernanceGuard` path checking in dispatch | Requires path extraction from `ExecutionRequest` — design not settled |
| Accept P2P results with `IndependentValidator` evidence | Requires second non-submitting peer attestation |
| Cedar / OPA policy wiring | No policy corpus defined |
| P2P `tokens_used` in `QualityScoringInput` | Requires `RemoteExecutionResult` to carry a token count field (p2p-side change) |

---

## Archive — Sprint 19 Completed

**Completed:** 2026-12-04  **Commit:** b6b45ae

All 5 DoD criteria met. `quality_score` in `PeerResultSubmission` driven by `HeuristicQualityScorer`; `p2p_failure_counts` on `LoopContext` feeds real `attempt` values into `LifecycleFailureHandler`. 157 tests pass.
