# URACE Sprint 5 — Runtime Loop Integration

**Sprint start:** 2026-12-04
**Primary objective:** Wire every Sprint 1–4 component (`AcceptedStateStore`, `AcceptanceRewardEngine`, `HeuristicQualityScorer`, `PeerReconciliationGateway`) into `LoopContext` so the runtime loop is an end-to-end validated pipeline, not a collection of independently-tested components.
**Deferred (A):** Live OpenHands integration — still pre-planned for Sprint 6; requires a fully-wired loop first.

---

## Context: What Sprints 1–4 Delivered

| Sprint | Delivered |
|---|---|
| Sprint 1 | G-01→G-11 closed; 9 DoD criteria; Tier 2/3 adapter scaffolding |
| Sprint 2 | Hermetic execution loop; G-10 anti-collusion; GovernanceGuard Ed25519 |
| Sprint 3 | AcceptedStateStore (disk persistence); HeuristicQualityScorer; PeerReconciliationGateway |
| Sprint 4 | AcceptanceRewardEngine; end-to-end UCR mint tests; DoD §7.7 integration |

**What is still missing before the loop is real:**
1. `LoopContext` has no `accepted_state` field — `AcceptedStateStore` is never touched during a live cycle.
2. `LoopContext` has no `quality_scorer` field — execution results are never quality-scored in the loop.
3. `LoopContext` has no `reconciliation_gateway` field — P2P results skip the reconciliation path.
4. No test drives `LoopContext` with all four components composed and verifies they talk to each other.

---

## Architectural note: where `AcceptedStateStore` fits

`AcceptedStateStore::accept_candidate()` requires `EvidenceRecord` from a peer — by design, self-certification is forbidden (DoD 3). Therefore:

- **Local execution path** — quality score is computed and logged; no acceptance occurs (no peer evidence). UCR continues to flow through the existing `handle_mint_signal()` / `GoalStore` path.
- **P2P execution path** — when a remote peer returns a result, build `EvidenceRecord` from the remote result hash + peer signature; call `accepted_state.accept_candidate()` → `AcceptanceRewardEngine` fires → UCR credited.

This keeps the invariant intact while making `AcceptedStateStore` live on the only path where it is semantically correct.

---

## Phase 1: Wire `AcceptedStateStore` + `AcceptanceRewardEngine` into `LoopContext`

### 1.1 — Read first

Before writing:
- `core/crates/urace/src/runtime_loop.rs` — full `LoopContext` struct and `LoopContext::new()`
- `core/crates/urace-state/src/accepted_state_store.rs` — `AcceptedStateStore::with_reward_engine()`, `accept_candidate()` signature
- `core/crates/urace-ledger/src/acceptance_reward.rs` — `AcceptanceRewardEngine::new()` signature
- `core/crates/urace/Cargo.toml` — which crates are already deps (not dev-deps)

### 1.2 — Add `accepted_state` field to `LoopContext`

In `runtime_loop.rs`:

1. Add field: `pub accepted_state: Arc<AcceptedStateStore>`
2. In `LoopContext::new()`, after `credit_ledger` is built, construct:
   ```rust
   let reward_engine = Arc::new(AcceptanceRewardEngine::new(
       Arc::clone(&credit_ledger),
       1_000_000_000_u128,  // max_supply_ucr
       10_000_u128,         // epoch_target_ucr
   ));
   let accepted_state = Arc::new(
       AcceptedStateStore::with_reward_engine(
           state_dir.join("accepted_state.json"),
           reward_engine,
       ).unwrap_or_else(|e| {
           tracing::warn!(error = %e, "accepted_state failed to open; using no-reward fallback");
           AcceptedStateStore::open(state_dir.join("accepted_state.json"))
               .expect("accepted_state fallback must open")
       })
   );
   ```
3. Add `accepted_state` to the returned `LoopContext { ... }` block.
4. Add `use urace_state::accepted_state_store::AcceptedStateStore;` and `use urace_ledger::AcceptanceRewardEngine;` to the imports.

Check `core/crates/urace/Cargo.toml`:
- `urace-state` must be a **main dep** (not dev-dep) — it was moved in Sprint 3; verify.
- `urace-ledger` is already a main dep; verify `AcceptanceRewardEngine` is re-exported from `urace_ledger`.

### 1.3 — P2P path: call `accept_candidate()` on remote success

In `dispatch_work()`, in the `Ok(remote_result)` branch after `advance_goal_from_task()`:

```rust
if remote_result.success {
    let work_id = task.task_id.clone();
    let peer_id_str = peer.peer_id.clone();
    // Build a minimal EvidenceRecord from the remote result hash.
    // Peer-signed evidence: use the remote result's output hash as the evidence payload.
    let output_bytes = remote_result.output.as_bytes();
    // evidence_id = sha2 hex of output
    let ev_id = {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(output_bytes);
        format!("{:x}", hash)
    };
    // Build EvidenceRecord — use the helper from urace_qualification
    // Only register if we have enough data for a valid submission.
    if let Ok(cid) = ctx.accepted_state.register_candidate(
        work_id.clone(),
        vec![ev_id.clone()],
    ) {
        // quality_score = tokens_used as a rough proxy (capped at 1.0)
        let quality_score = (1.0 - (remote_result.tokens_used as f64 / 100_000.0)).max(0.0).min(1.0);
        // Build a minimal EvidenceRecord — no crypto signing for the stub path.
        // Real peer evidence arrives via PeerReconciliationGateway (Phase 3).
        // For now, skip accept_candidate — we have no peer-signed evidence.
        // Log the registration for observability; acceptance requires Phase 3.
        debug!(
            work_id = %work_id,
            peer_id = %peer_id_str,
            cid = %cid,
            quality_score,
            "P2P candidate registered; acceptance deferred to reconciliation path"
        );
        let _ = (cid, quality_score); // suppress unused warnings until Phase 3
    }
}
```

**Note**: Full `accept_candidate()` with real `EvidenceRecord` is wired in Phase 3 when `PeerReconciliationGateway` is live. Phase 1 just ensures `accepted_state` is in `LoopContext` and reachable from `dispatch_work`.

---

## Phase 2: Wire `HeuristicQualityScorer` into `LoopContext`

### 2.1 — Add `quality_scorer` field to `LoopContext`

1. Add field: `pub quality_scorer: Arc<dyn urace_qualification::QualityScorer>`
2. In `LoopContext::new()`, construct:
   ```rust
   let quality_scorer: Arc<dyn urace_qualification::QualityScorer> =
       Arc::new(urace_qualification::HeuristicQualityScorer);
   ```
3. Add `quality_scorer` to the returned struct.
4. Verify `urace-qualification` is a main dep (not dev-dep only) in `core/crates/urace/Cargo.toml`. Add if missing.

### 2.2 — Score executions in `dispatch_work()`

In the local execution path, after `let exec_result = ...` and the `Ok(ref result)` branch, before `advance_goal_from_task()`:

```rust
// Score the execution quality for telemetry; does not gate local UCR (no peer evidence).
let quality_input = urace_qualification::QualityScoringInput {
    work_id: task.task_id.clone(),
    diff: String::new(),            // no diff available in local path
    test_output: result.output.clone().unwrap_or_default(),
    tokens_used: result.tokens_used,
    wall_seconds: duration_ms / 1000.0,
    baseline_score: 0.0,
};
let quality_score = ctx.quality_scorer.score(&quality_input)
    .unwrap_or(0.0);
debug!(task_id = %task.task_id, quality_score, "local execution quality scored");
```

Do the same in the P2P `Ok(remote_result)` branch, using `remote_result.tokens_used` and `remote_result.output`.

**Check actual field names** — read `ExecutionResult` struct and `RemoteExecutionResult` struct (or whatever the P2P RPC returns) before writing. Use `grep -rn "pub struct.*Result" core/crates/urace-executor/src/ core/crates/urace-p2p/src/` to find them.

### 2.3 — Export check

Verify `urace_qualification::QualityScoringInput`, `urace_qualification::QualityScorer`, and `urace_qualification::HeuristicQualityScorer` are all re-exported from `crates/urace-qualification/src/lib.rs`. Add any missing re-exports there (do not change the scorer implementation).

---

## Phase 3: Wire `PeerReconciliationGateway` into `LoopContext`

### 3.1 — Add `reconciliation_gateway` field to `LoopContext`

Read first:
- `core/crates/urace-governance/src/peer_reconciliation.rs` — `PeerReconciliationGateway::new()` signature, `evaluate()` signature
- `core/crates/urace-governance/src/reconciliation.rs` — `ReconciliationEngine::new()`, `with_scorer()`
- `core/crates/urace-governance/src/lib.rs` — what is re-exported
- `core/crates/urace-governance/Cargo.toml`

1. Add field: `pub reconciliation_gateway: Arc<PeerReconciliationGateway>`
2. In `LoopContext::new()`, construct:
   ```rust
   let reconciliation_engine = urace_governance::ReconciliationEngine::new()
       .with_scorer(Arc::clone(&quality_scorer));
   let no_op_admission = Arc::new(urace_governance::NoOpAdmissionAdapter);
   let reconciliation_gateway = Arc::new(
       urace_governance::PeerReconciliationGateway::new(reconciliation_engine, no_op_admission)
   );
   ```
   Adapt to actual constructor signatures — read them before writing.
3. Add `reconciliation_gateway` to returned struct.
4. Add `urace-governance = { path = "../urace-governance" }` to `[dependencies]` in `core/crates/urace/Cargo.toml` if not already present.

### 3.2 — Call `reconciliation_gateway.evaluate()` on P2P result

In `dispatch_work()` P2P path, after `advance_goal_from_task()` and the Phase 1 candidate registration:

```rust
// Reconcile the remote result through the gateway.
let peer_submission = urace_governance::PeerResultSubmission {
    work_id: task.task_id.clone(),
    peer_id: peer.peer_id.clone(),
    result_hash: ev_id.clone(),
    quality_score, // from Phase 2 scorer
    tokens_used: remote_result.tokens_used,
    wall_seconds: duration_ms / 1000.0,
};
match ctx.reconciliation_gateway.evaluate(peer_submission) {
    Ok(verdict) => debug!(task_id = %task.task_id, ?verdict, "peer result reconciled"),
    Err(e) => debug!(error = %e, task_id = %task.task_id, "peer reconciliation skipped"),
}
```

Adapt field names and types to match actual `PeerResultSubmission` struct — read it before writing.

---

## Phase 4: End-to-end loop integration test

New file: `core/crates/urace/tests/loop_integration.rs`

4 tests (all hermetic — no network, `network.enabled = false`):

1. `loop_context_wires_all_components` — `LoopContext::new()` succeeds; verify the new fields compile and are accessible: `ctx.accepted_state`, `ctx.quality_scorer`, `ctx.reconciliation_gateway`.

2. `three_cycles_no_regression` — create `LoopContext`, add one source, run `run_one_cycle()` 3 times, assert `ctx.status.lock().cycle_count == 3` and no panic.

3. `quality_scorer_scores_execution` — call `ctx.quality_scorer.score(&QualityScoringInput { work_id: "t1".into(), diff: "".into(), test_output: "ok".into(), tokens_used: 50_000, wall_seconds: 1.0, baseline_score: 0.0 })` → result is `Ok(score)` with `0.0 <= score <= 1.0`.

4. `accepted_state_snapshot_accessible` — call `ctx.accepted_state.snapshot()` → `Ok(state)` without panic; `state.accepted_contributions.is_empty()` on a fresh context.

Add dev-dep `tokio` with `full` features if needed (already in Cargo.toml). Ensure `urace-governance` is in dev-deps or main deps of `urace/Cargo.toml`.

---

## Phase 5: DoD regression pass

After all phases pass compilation:

```sh
cd core
cargo test --test dod 2>&1 | tail -15        # all 10 tests still pass
cargo test --test ucr_economy 2>&1 | tail -8  # 4 tests still pass
cargo test -p urace-ledger 2>&1 | tail -5     # still green
cargo test --test loop_integration 2>&1       # 4 new tests pass
cargo build 2>&1 | tail -3                    # clean build
```

Fix any regression before committing. Do not add `#[ignore]` to any test.

---

## Definition of Done — Sprint 5

Sprint 5 is complete when **all** of the following pass:

1. `cargo build` — zero errors; `LoopContext` has `accepted_state`, `quality_scorer`, `reconciliation_gateway` fields.
2. `cargo test --test loop_integration` — 4 new tests pass.
3. `cargo test --test dod` — all 10 DoD tests still pass (no regression).
4. `cargo test --test ucr_economy` — 4 UCR economy tests still pass.
5. `cargo test -p urace-ledger` — all pass.
6. `cargo test -p urace-benchmarking` — 67 tests pass, floor holds.

---

## Deferred to Sprint 6

| Item | Reason |
|---|---|
| Live OpenHands integration | Loop must be fully wired before live executor is meaningful |
| Temporal lifecycle durability | No live Temporal server |
| Cedar / OPA policy wiring | No policy corpus defined yet |
| SPIFFE/SPIRE workload identity | Multi-executor deployment not yet validated |
| Multi-peer live network test | Requires ≥ 2 nodes |
| Sigstore live bundle verification | Requires Rekor transparency log |
