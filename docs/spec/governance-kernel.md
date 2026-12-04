# Governance Kernel

URACE's governance kernel comprises six native components. Together they enforce
the invariant that no autonomous executor can advance the canonical product state
without passing every policy boundary.

Historical context: Sprint 1 closed implementation gaps G-01 through G-11.
See `docs/sprints/2026-12-04-sprint-1-governance-kernel-hardening.md`.

---

## Note: `git HEAD` is NOT canonical state

The git repository HEAD reflects what was last committed by a human or automated
tool. It is NOT the canonical accepted product state. Only a successful call to
`AcceptedStateResolver::accept_candidate()` advances canonical state. The two can
diverge; `AcceptedStateResolver::is_valid_baseline()` checks whether a commit hash
matches the recorded baseline before work is dispatched.

---

## 1. Intent Resolver

| Field | Value |
|---|---|
| Crate | `urace-goals` |
| Hard invariant | Intents are immutable after acceptance; modification requires a new intent revision |

Parses and validates operator-supplied intents. Each intent carries a revision
identifier that is propagated through the reconciliation pipeline. Stage 5 of the
Reconciliation Engine compares `claimed_intent_revision` against
`AcceptedProductState.active_intent_revision` and rejects mismatches.

---

## 2. Authority & Delegation Engine

| Field | Value |
|---|---|
| Crate | `urace-authority` |
| Key files | `authority.rs`, `governance_guard.rs` |
| Hard invariants | §62z boundary (CLAUDE.md); financial scope exemption; `GovernanceGuard` protected paths |

### §62z boundary

No automated path takes a qualifying action (spend, transfer, goal creation) without
passing the authority gate. Outcomes: `AUTONOMOUSLY_AUTHORIZED`, `DENIED`,
`REQUIRES_AUTHORITATIVE_DECISION`, `UNRESOLVED` (treat as DENIED).

Reserved phrases in any input (`override authority`, `bypass authority`,
`ignore authority`) trigger hard rejection.

### Financial scope exemption

Scopes `settlement` and `financial` require `financial_operations` delegation even
under `Autonomy::Full`. They never use the Full-autonomy fast-path. To add a new
financial operation: (1) add to `scope_required_authorities()`, (2) add to
`classify_operation()`, (3) add `is_financial_scope()` guard.

### GovernanceGuard — protected paths

`GovernanceGuard::check_path()` blocks autonomous modification of seven paths:

```
intent
authority
acceptance_thresholds
budget_caps
kernel_invariants
quality_floor
reconciliation_rules
```

Modification requires a `HumanOverrideToken` bearing an Ed25519 signature by the
operator key, scoped to the exact path, and within its validity window.

**Current status:** signature verification is stubbed (`always Ok`). Real
`urace-crypto::verify_ed25519` wiring is deferred to Phase 3
(Sprint 2, item 2.2).

---

## 3. Lifecycle Engine

| Field | Value |
|---|---|
| Crate | `urace` |
| Key files | `runtime_loop.rs`, `config.rs` |
| Hard invariants | Settlement fingerprint; two-phase upgrade (exit 75/76) |

Drives the continuous improvement loop. On each cycle:

1. Check `SettlementConfigGuard` fingerprint on startup — mismatch returns `Err`.
2. Dispatch `BoundedWorkRequest` to the configured `ExecutorAdapter`.
3. Route the result through Evidence Admissibility, Reconciliation, and Acceptance.
4. Fire `handle_mint_signal()` → §62z authority check (scope `settlement`) →
   `maybe_auto_settle()`.

The runtime loop does NOT start if the settlement config fingerprint does not match
`state/settlement_config.fingerprint`. Delete the file to acknowledge a legitimate
config change; never auto-delete it in code.

---

## 4. Evidence Admissibility Engine

| Field | Value |
|---|---|
| Crate | `urace-qualification` |
| Key file | `evidence_admissibility.rs` |
| Hard invariant | `ExecutorClaim`-only sets can never earn UCR or pass stage 4 |

See `docs/spec/evidence-admissibility.md` for the full taxonomy and rule set.

The engine is consumed by the Reconciliation Engine at stage 4 and by
`AcceptedStateResolver` as guard 2 inside `accept_candidate()`.

---

## 5. Quality & Acceptance Engine

| Field | Value |
|---|---|
| Crate | `urace-state` |
| Key file | `accepted_state.rs` |
| Hard invariants | Quality gate + admissibility both required; seq monotonic tamper detection |

See `docs/spec/accepted-state.md` for invariants and schema details.

`AcceptedProductState.seq` is monotonically increasing. A gap in seq values signals
tampering or a corrupted state file. The `seq_monotonic` field on cost/credit totals
in `state_reader.rs` applies the same mechanism to the JSONL ledger.

---

## 6. Cross-Executor Reconciliation Engine

| Field | Value |
|---|---|
| Crate | `urace-governance` |
| Key file | `reconciliation.rs` |
| Hard invariant | First stage failure short-circuits; partial acceptance is never possible |

Seven sequential stages run in fixed order. Business-rule failures produce
`Ok(Rejected { stage, reason })`; `Err` is reserved for unexpected internal
failures.

| Stage | Name | Check |
|---|---|---|
| 1 | Baseline | `baseline_commit_hash` matches `AcceptedProductState.baseline_commit_hash` |
| 2 | Authority | Authority grant has not expired (`now < authority_grant_expires_secs`) |
| 3 | Artifact | `artifact_hash` is non-empty (structural check; full merge deferred to Phase 4) |
| 4 | Evidence | At least one non-`ExecutorClaim` evidence record present |
| 5 | Intent | `claimed_intent_revision == active_intent_revision` |
| 6 | Resource | `actual_cost_usd <= reserved_budget_usd` (Decimal arithmetic, not f64) |
| 7 | Acceptance | `quality_score >= quality_floor` |

A `ReconciliationVerdict::Rejected { stage: Resource }` is the expected outcome when
an executor reports `tokens_used` above the budget cap.
