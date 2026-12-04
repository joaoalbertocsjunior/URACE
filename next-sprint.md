# URACE Sprint 3 — Persistent State, Quality Scoring & Multi-Peer Foundation

**Sprint start:** 2026-12-04
**Primary objective (A):** Make the governance kernel persistently deployable — wire `AcceptedStateResolver` to disk and build a real quality delta calculator so the acceptance gate is backed by actual measurement, not caller-supplied floats.
**Secondary objective (C):** Scaffold the two-node reconciliation path so multi-peer work can be validated in Sprint 4 without requiring live peers now.
**Documented / deferred (B):** Live OpenHands integration — blocked on A landing first; activate in Sprint 4.

---

## Context: What Sprints 1–2 Delivered

| Sprint | Delivered |
|---|---|
| Sprint 1 | G-01→G-11 closed; all 9 DoD criteria verified; Tier 2/3 adapter interfaces scaffolded |
| Sprint 2 | Hermetic execution loop (mock OpenHands); G-10 anti-collusion; GovernanceGuard Ed25519; README + 4 spec files |

**What is still missing before production deployment:**
1. `AcceptedProductState` is never written to disk — a restart loses all accepted state.
2. `ReconciliationEngine` stage 7 accepts a `quality_score` float that is always caller-supplied with no computation; there is no real quality delta calculator.
3. The two-node reconciliation path (peer submits work, kernel reconciles against local accepted state) has no integration test.

---

## Phase 1: Persistent Accepted State (Primary — no external services)

### 1.1 — `AcceptedStateStore` (new: `urace-state/src/accepted_state_store.rs`)

Wrap `AcceptedStateResolver` with a file-backed persistence layer:

```rust
pub struct AcceptedStateStore {
    resolver: AcceptedStateResolver,
    path: PathBuf,
}
```

Behaviour:
- `AcceptedStateStore::open(path: &Path) -> Result<Self, StateStoreError>` — loads state from `path` if it exists; creates a fresh `AcceptedProductState` with `seq = 0` if absent. Verifies seq continuity on load — returns `Err(StateStoreError::TamperDetected { expected, got })` if gap detected.
- `accept_candidate(…)` — delegates to `AcceptedStateResolver::accept_candidate()`; on `Ok`, atomically writes the new state to `path` via a write-to-temp-then-rename pattern (never corrupts the file on crash mid-write).
- `register_candidate(…)` — delegates; writes pending state immediately (pending candidates must survive restarts too).
- `snapshot()` — delegates.
- State file format: pretty-printed JSON (same schema as `AcceptedProductState`; already `serde` derived).
- The file path is `state/accepted_state.json` relative to the data directory. It is **gitignored** (already covered by `state/state.json` rule in `.gitignore` — verify).

Error type `StateStoreError`:
```
IoError(std::io::Error)
SerdeError(serde_json::Error)
TamperDetected { expected_seq: u64, got_seq: u64 }
```

Write 6 tests:
- `open_creates_fresh_state_when_absent`
- `accept_persists_to_disk`
- `reload_restores_exact_state` — write, drop, reopen, assert all fields equal
- `tamper_detected_on_seq_gap` — write state with seq=5, attempt to load it into a store that last wrote seq=3 → `Err(TamperDetected)`
- `atomic_write_does_not_corrupt` — simulate a mid-write crash by checking temp file is cleaned up
- `register_candidate_persists`

### 1.2 — Wire `AcceptedStateStore` into `runtime_loop.rs`

Replace the in-memory `AcceptedStateResolver` construction in `runtime_loop.rs` with `AcceptedStateStore::open(&config.data_dir.join("accepted_state.json"))`. On `Err(TamperDetected)`, log the error and return `Err` from `LoopContext::new()` (same pattern as `SettlementConfigGuard` fingerprint mismatch).

Add `data_dir: PathBuf` to `LoopConfig` if not already present. Default: `PathBuf::from("state")`.

---

## Phase 2: Real Quality Scoring (Primary — no external services)

### 2.1 — `QualityScorer` trait (new: `urace-qualification/src/quality_scorer.rs`)

```rust
pub trait QualityScorer: Send + Sync {
    /// Score a candidate result against the accepted baseline.
    /// Returns a value in [0.0, 1.0]; higher is better.
    fn score(&self, input: &QualityScoringInput) -> Result<f64, QualityScorerError>;
}

pub struct QualityScoringInput {
    pub work_id: String,
    /// Diff of changes produced by the executor (unified diff format).
    pub diff: String,
    /// Test output from the executor (stdout of `cargo test` or equivalent).
    pub test_output: String,
    /// Number of tokens consumed.
    pub tokens_used: u64,
    /// Wall time in seconds.
    pub wall_seconds: u64,
    /// The accepted baseline score for this work item (0.0 if first attempt).
    pub baseline_score: f64,
}
```

Error type:
```
NotEnoughInformation
ScoringFailed(String)
```

### 2.2 — `HeuristicQualityScorer` (implements `QualityScorer`)

A deterministic, dependency-free scorer that computes `quality_score` from observable signals:

| Signal | Weight | Computation |
|---|---|---|
| Test pass rate | 0.50 | Parse `cargo test` output: `passed / (passed + failed)`; 0.0 if no tests found |
| Diff coverage | 0.25 | `min(1.0, changed_lines / 10)` — rewards non-trivial changes; 0.0 for empty diff |
| Efficiency | 0.15 | `max(0.0, 1.0 - tokens_used / 100_000)` — penalises excessive token use |
| Regression guard | 0.10 | `1.0` if `score > baseline_score - 0.05`; `0.0` if regression exceeds 5% |

Final score: weighted sum of the four signals, clamped to `[0.0, 1.0]`.

Parsing rules for test output:
- Match `test result: ok. N passed; M failed` (standard `cargo test` format).
- If no match found → `test_pass_rate = 0.5` (unknown, not penalised heavily).
- Empty `test_output` string → `test_pass_rate = 0.5`.

Write 7 tests covering: all-pass output, mixed pass/fail, empty diff, large diff, token efficiency boundary, regression guard trigger, and no test output.

### 2.3 — Wire `QualityScorer` into `ReconciliationEngine`

Add an optional `quality_scorer: Option<Arc<dyn QualityScorer>>` field to `ReconciliationEngine`. When present, stage 7 calls `scorer.score(&input)` to compute `quality_score` rather than using the caller-supplied float. When absent (default), behaviour is unchanged — caller-supplied float is used as before.

Add `ReconciliationEngine::with_scorer(quality_floor: f64, scorer: Arc<dyn QualityScorer>) -> Self` constructor.

This is backward-compatible: all existing tests continue to pass with the default constructor.

---

## Phase 3: Two-Node Reconciliation Scaffolding (Parallel to Phases 1–2)

**Goal:** Prove that a result submitted by a remote peer can be reconciled against the local kernel's `AcceptedProductState` without both nodes being live. No network required — use the existing `PeerAdmissionContract` and `ReconciliationEngine` with a simulated remote peer.

### 3.1 — `PeerResultSubmission` type (new: `urace-types/src/peer_result.rs`)

```rust
pub struct PeerResultSubmission {
    pub submitter_peer_id: String,
    pub work_id: String,
    pub baseline_commit_hash: String,
    pub artifact_hash: String,
    pub evidence_records: Vec<EvidenceRecord>,
    pub claimed_intent_revision: String,
    pub actual_cost_usd: Decimal,
    pub quality_score: f64,
    pub submitted_at_secs: u64,
}
```

Re-export from `urace-types/src/lib.rs`.

### 3.2 — `PeerReconciliationGateway` (new: `urace-governance/src/peer_reconciliation.rs`)

Wraps `ReconciliationEngine` and `PeerAdmissionContract` to handle the two-node case:

```rust
pub struct PeerReconciliationGateway {
    engine: ReconciliationEngine,
    admission: Arc<dyn PeerAdmissionContract>,
}
```

Single method:
```rust
pub fn evaluate(
    &self,
    submission: &PeerResultSubmission,
    accepted_state: &AcceptedProductState,
    now_secs: u64,
) -> Result<ReconciliationVerdict, PeerReconciliationError>
```

Logic:
1. Check peer admission: `self.admission.evaluate(&submission.submitter_peer_id, 0, 0, now_secs)` — if `AdmissionDecision::Denied`, return `Err(PeerNotAdmitted)`.
2. Check quarantine: if peer is quarantined, return `Err(PeerQuarantined)`.
3. Build `ReconciliationInput` from the submission fields.
4. Delegate to `self.engine.reconcile(input, accepted_state, now_secs)`.

Error type: `PeerNotAdmitted`, `PeerQuarantined`, `ReconciliationFailed(ReconciliationError)`.

### 3.3 — Integration test (new: `core/crates/urace/tests/two_node_reconciliation.rs`)

Write 4 tests:
- `peer_submission_accepted` — admitted peer, valid baseline, admissible evidence → `Accepted`.
- `quarantined_peer_rejected` — peer in quarantine → `Err(PeerQuarantined)` before reconciliation runs.
- `unadmitted_peer_rejected` — peer fails sybil gate → `Err(PeerNotAdmitted)`.
- `peer_stale_baseline_rejected` — admitted peer but stale `baseline_commit_hash` → `Rejected { stage: Baseline }`.

---

## Phase B: Live OpenHands Integration (Deferred — activate Sprint 4)

Document here for planning continuity. Do not implement in Sprint 3.

**Prerequisites before Sprint 4 can begin:**
1. Sprint 3 Phase 1 must be merged — the kernel must write accepted state to disk before a live executor can be meaningfully run against it.
2. An OpenHands Agent Server must be reachable at a known endpoint (local Docker or remote).
3. `OpenHandsAdapter` reads `base_url` from `LoopConfig` (already supported since Sprint 2).

**Sprint 4 Phase 1 scope (pre-planned):**
- Wire `LoopConfig.openhands_base_url: Option<String>` — when `Some`, construct `OpenHandsAdapter`; when `None`, fall back to `NativeBootstrapExecutor`.
- Run a real improvement cycle: a small well-defined task (e.g. "add a missing doc comment to one public function") submitted via `BoundedWorkRequest`, executed by OpenHands, result admitted through the full governance pipeline, state written to disk, kernel restarts and reads it back.
- Pass criteria: state survives restart; quality scorer grades the diff; accepted contribution is recorded with the real artifact hash.

---

## Dependency Selection & License Notes

No new external crates required for any phase. All phases use in-workspace crates only:
- Phase 1 uses `serde_json` (workspace), `std::fs`, `std::io` (stdlib).
- Phase 2 uses `regex-lite` (already workspace dep) for test output parsing.
- Phase 3 uses `urace-p2p`, `urace-governance`, `urace-types` (all in-workspace).

---

## Definition of Done — Sprint 3

Sprint 3 is complete when **all** of the following pass with no external services:

1. `cargo test -p urace-state` — 6 new `AcceptedStateStore` tests pass including tamper detection and reload.
2. `cargo test -p urace-qualification` — 7 new `HeuristicQualityScorer` tests pass.
3. `cargo test --test two_node_reconciliation` — 4 new peer reconciliation tests pass.
4. `cargo test --test dod` — all 9 Sprint 1 DoD criteria still pass (no regression).
5. `cargo test --test e2e_execution_loop` — all 4 Sprint 2 e2e tests still pass (no regression).
6. `cargo build` — full workspace, clean, zero errors.
7. Restart simulation: a test writes `AcceptedProductState` to a temp file, drops the store, reopens it, and asserts the state is byte-for-byte equivalent to what was written.
