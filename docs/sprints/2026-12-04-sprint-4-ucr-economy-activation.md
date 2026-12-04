# URACE Sprint 4 — UCR Economy Activation & Benchmark Validation

**Sprint start:** 2026-12-04
**Primary objective (B):** Wire the UCR minting path end-to-end: `accept_candidate()` → `mint_tokens()` → `credit_ledger.credit()`. The economic flywheel — quality-gated rewards, no mint on rejection, UCR balance decoupled from governance weight — has never been exercised in a full cycle.
**Secondary objective (C):** Validate the 30% cost-savings floor claimed in CLAUDE.md against the new cost model; update PROGRESS.md to reflect Sprints 1–4.
**Deferred (A):** Live OpenHands integration — pre-planned for Sprint 5 once UCR economy is validated.

---

## Context: What Sprints 1–3 Delivered

| Sprint | Delivered |
|---|---|
| Sprint 1 | G-01→G-11 closed; 9 DoD criteria verified; Tier 2/3 adapter scaffolding |
| Sprint 2 | Hermetic execution loop; G-10 anti-collusion; GovernanceGuard Ed25519; docs |
| Sprint 3 | AcceptedStateStore (disk persistence); HeuristicQualityScorer; PeerReconciliationGateway |

**What is still missing before the economic model is real:**
1. `accept_candidate()` succeeds but no UCR is ever minted — the reward path is dead code.
2. The `mint_tokens()` formula in `urace-economics` has never been called from a governance decision point.
3. The DoD §7.7 invariant ("UCR balance must not increase governance authority") has a unit assertion but no integration test that attempts the bypass and confirms rejection.
4. The 30% cost-savings floor in `urace-benchmarking/cost_savings.rs` has not been run against the new `HeuristicQualityScorer`-backed cost model.

---

## Phase 1: UCR Mint Path (Primary — no external services)

### 1.1 — Understand existing APIs before writing (read first)

Before implementing anything, read:
- `core/crates/urace-economics/src/` — `mint_rate.rs` for `mint_tokens()` and `MINT_MIN_SCORE_DELTA`
- `core/crates/urace-ledger/src/credit_ledger.rs` — `CreditLedger::credit()`, `debit()`, `balance()`
- `core/crates/urace-ledger/src/units.rs` — `UNIT`, `PEER_CAP`
- `core/crates/urace-state/src/accepted_state_store.rs` — `accept_candidate()` return type
- `core/crates/urace-ledger/src/lib.rs` — what is re-exported

### 1.2 — `AcceptanceRewardEngine` (new: `urace-ledger/src/acceptance_reward.rs`)

A thin bridge that fires after `accept_candidate()` succeeds:

```rust
pub struct AcceptanceRewardEngine {
    credit_ledger: Arc<CreditLedger>,
    total_issued_ucr: Arc<Mutex<u128>>,
    max_supply_ucr: u128,
    epoch_target_ucr: u128,
}
```

Single public method:

```rust
pub fn reward_acceptance(
    &self,
    peer_id: &str,
    quality_score: f64,
    baseline_score: f64,
    work_id: &str,
) -> Result<u128, RewardError>
```

Logic:
1. `score_delta = quality_score - baseline_score`
2. If `score_delta <= MINT_MIN_SCORE_DELTA` → return `Ok(0)` (no mint; not an error).
3. Call `urace_economics::mint_tokens(score_delta, *self.total_issued_ucr.lock(), self.max_supply_ucr, self.epoch_target_ucr)` → `mint_amount: u128`.
4. If `mint_amount == 0` → return `Ok(0)`.
5. Call `self.credit_ledger.credit(peer_id, mint_amount as i64, "acceptance_reward", Some(json!({"work_id": work_id, "quality_score": quality_score, "score_delta": score_delta})))`.
6. Add `mint_amount` to `*self.total_issued_ucr.lock()`.
7. Return `Ok(mint_amount)`.

Error type:
```rust
#[derive(Debug, thiserror::Error)]
pub enum RewardError {
    #[error("ledger error: {0}")]
    Ledger(String),
    #[error("peer cap exceeded for peer '{0}'")]
    PeerCapExceeded(String),
}
```

Write these 7 tests (use `tempfile::TempDir` for ledger files):

1. `positive_delta_mints_ucr` — `quality_score=0.9`, `baseline_score=0.5` → `mint_amount > 0`, balance incremented.
2. `zero_delta_no_mint` — `quality_score=0.7`, `baseline_score=0.7` → `Ok(0)`, balance unchanged.
3. `negative_delta_no_mint` — `quality_score=0.4`, `baseline_score=0.8` → `Ok(0)`, balance unchanged.
4. `mint_below_score_delta_threshold` — `score_delta` just below `MINT_MIN_SCORE_DELTA` → `Ok(0)`.
5. `total_issued_tracks_across_calls` — two sequential acceptances; `total_issued_ucr` grows and emission rate decreases (log curve).
6. `near_max_supply_mint_approaches_zero` — `total_issued_ucr` set to 99% of `max_supply_ucr` → `mint_amount` is very small.
7. `reward_does_not_affect_governance_weight` — after `reward_acceptance`, call `GovernanceGuard::check_path("authority", None, t, None)` → still `Err(ProtectedPath)`. UCR balance has zero effect on authority decisions.

Export from `urace-ledger/src/lib.rs`.

### 1.3 — Wire `AcceptanceRewardEngine` into `AcceptedStateStore`

Add an optional `reward_engine: Option<Arc<AcceptanceRewardEngine>>` field to `AcceptedStateStore`.

Add constructor: `AcceptedStateStore::with_reward_engine(path, engine: Arc<AcceptanceRewardEngine>) -> Result<Self, StateStoreError>`.

In `accept_candidate()`, after successful state persistence, if `reward_engine` is `Some(engine)`:
- Extract `quality_score` from the returned `AcceptedProductState`'s most recent accepted contribution.
- Call `engine.reward_acceptance(peer_id, quality_score, baseline_score, work_id)` where `peer_id` defaults to `"local"` when not supplied.
- Log the mint result; do not propagate reward errors (ledger errors must not block acceptance).

Add `peer_id: Option<&str>` and `baseline_score: f64` parameters to `accept_candidate()`. All existing call sites pass `None` / `0.0` to preserve current behaviour.

### 1.4 — End-to-end UCR integration test (new: `core/crates/urace/tests/ucr_economy.rs`)

Write 4 tests:

1. `acceptance_mints_ucr` — full path: `AcceptedStateStore::with_reward_engine` → `register_candidate` → `accept_candidate(peer_id=Some("peer-1"), baseline_score=0.3)` with `quality_score=0.9` → assert `credit_ledger.balance("peer-1") > 0`.
2. `rejection_mints_nothing` — attempt acceptance with `quality_gate_passed=false` → `Err`; assert balance unchanged.
3. `no_evidence_mints_nothing` — attempt acceptance with only `ExecutorClaim` evidence → `Err`; assert balance unchanged.
4. `ucr_balance_does_not_bypass_authority` — peer accumulates UCR via multiple acceptances; then `GovernanceGuard::check_path("intent", None, t, None)` → still `Err(ProtectedPath)`.

---

## Phase 2: Benchmark Validation & Cost-Savings Floor (Secondary)

### 2.1 — Run and audit `urace-benchmarking` test suite

Run `cargo test -p urace-benchmarking` and report results. The 30% cost-savings floor is enforced in `cost_savings.rs` per CLAUDE.md.

If any benchmark test fails: diagnose whether it is a stale baseline, a real regression from the new cost model, or a test bug. Fix the root cause — do not lower the floor or add `#[ignore]`.

If all tests pass: no action needed beyond confirming.

### 2.2 — Validate `HeuristicQualityScorer` cost interaction

The `HeuristicQualityScorer` token efficiency signal uses `tokens_used / 100_000` as the penalty threshold. Verify this is consistent with the `urace-cost` pricing table baseline — specifically that a task consuming 100,000 tokens at model pricing does not violate the 30% savings claim. Write one cross-crate test in `urace-benchmarking` or `urace-cost` that asserts:

> `HeuristicQualityScorer` efficiency score of 0.0 (100k tokens) corresponds to a cost within the model's direct-call pricing, not an artificial floor.

### 2.3 — Update `PROGRESS.md`

`PROGRESS.md` is gitignored (do not commit it). Rewrite it to reflect the actual current state: Sprint 1–4 delivered, GovernanceKernel complete, what is still pending (live OpenHands, Temporal, multi-peer live test). Remove all Python→Rust port language — that migration is complete and irrelevant now.

---

## Phase 3: DoD §7.7 Integration Assertion (Parallel)

Sprint 1 DoD criterion 7 ("UCR balance must not increase governance authority") was verified structurally in `dod7_ucr_trust_separation`. Now that `AcceptanceRewardEngine` actually mints UCR into `CreditLedger`, add a true integration assertion:

Add one test to `core/crates/urace/tests/dod.rs` (or a new file) named `dod7_integration_ucr_does_not_buy_authority`:

1. Create `AcceptedStateStore::with_reward_engine(...)`.
2. Run 10 acceptance cycles for `"peer-rich"` — accumulate substantial UCR balance.
3. Confirm `credit_ledger.balance("peer-rich") > 0`.
4. Assert `GovernanceGuard::check_path("intent", None, now, None)` → `Err(ProtectedPath)`.
5. Assert `GovernanceGuard::check_path("budget_caps", None, now, None)` → `Err(ProtectedPath)`.
6. Assert `GovernanceGuard::check_path("kernel_invariants", None, now, None)` → `Err(ProtectedPath)`.

This closes the loop: a peer can earn real UCR via real quality work and still cannot touch governance paths.

---

## Deferred to Sprint 5

| Item | Reason |
|---|---|
| Live OpenHands integration | UCR economy must be real before rewards are meaningful for a live executor |
| Temporal lifecycle durability | No live Temporal server |
| Cedar / OPA policy wiring | No policy corpus defined yet |
| SPIFFE/SPIRE workload identity | Multi-executor deployment not yet validated |
| Multi-peer live network test | Requires ≥ 2 nodes |
| Sigstore live bundle verification | Requires Rekor transparency log |

---

## Definition of Done — Sprint 4

Sprint 4 is complete when **all** of the following pass with no external services:

1. `cargo test -p urace-ledger` — 7 new `AcceptanceRewardEngine` tests pass.
2. `cargo test --test ucr_economy` — 4 integration tests pass; balance increments on acceptance, unchanged on rejection.
3. `cargo test -p urace-benchmarking` — all existing tests pass; 30% savings floor holds.
4. `dod7_integration_ucr_does_not_buy_authority` passes — rich peer cannot touch governance paths.
5. `cargo test --test dod` — all 9 Sprint 1 DoD criteria still pass (no regression).
6. `cargo build` — full workspace, clean, zero errors.
