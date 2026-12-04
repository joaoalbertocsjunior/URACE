# Evidence Admissibility

The `EvidenceAdmissibilityPipeline` in `core/crates/urace-qualification/src/evidence_admissibility.rs`
governs which evidence records may qualify a work result for acceptance and UCR
minting.

---

## `SourceType` taxonomy

| Variant | Tier | Admissible | Notes |
|---|---|---|---|
| `ExecutorClaim` | 0 | Never | An executor's self-report; always inadmissible without corroboration |
| `DeterministicTest` | 1 | Yes | Reproducible test output with matching hash |
| `IndependentValidator` | 2 | Yes | Validation from a peer other than the submitter |
| `CryptographicAttestation` | 3 | Yes | Hardware or TPM attestation |
| `HumanApproval` | 4 | Yes | Explicit human sign-off; highest tier |

Higher tier values indicate stronger evidence. `strongest_source()` returns the
highest-tier non-`ExecutorClaim` record in a set, or `Err(ExecutorClaimOnly)` when
every record is a claim.

---

## Rules applied by `EvidenceAdmissibilityPipeline::assess()` (in order)

**Rule 1 — ExecutorClaim always inadmissible.**
Any record with `source_type == ExecutorClaim` returns
`Err(EvidenceAdmissibilityError::ExecutorClaimOnly)` immediately, regardless of
other fields.

**Rule 2 — Self-validation guard for `IndependentValidator` records.**
When `source_type == IndependentValidator` and `record.submitter_peer_id` is `Some(s)`:

- If `validator_peer_id` is `None` → `Err(SelfValidation { submitter_peer_id: s })`.
- If `validator_peer_id == Some(s)` (same peer) → `Err(SelfValidation { submitter_peer_id: s })`.
- If `validator_peer_id == Some(v)` where `v != s` → rule passes.

**Rule 3 — Payload hash integrity.**
The SHA-256 hex of `payload_bytes` must match `record.payload_hash`.
Mismatch returns `Err(HashMismatch)`.

---

## G-10 peer attribution fields

`EvidenceRecord` carries two optional attribution fields:

| Field | Type | Purpose |
|---|---|---|
| `submitter_peer_id` | `Option<String>` | peer_id of the node that submitted the evidence |
| `submitter_reputation_snapshot` | `Option<u64>` | submitter's reputation score at submission time |

Callers should populate these whenever evidence originates from a remote peer.
They are propagated into the accepted state and are available for audit.

---

## G-10 graph-edge anti-collusion rule

**Location:** `urace-p2p/src/peer_admission.rs` + `urace-qualification/src/evidence_admissibility.rs`

Implemented in Phase 2 (Sprint 1 deferred item, closed in Sprint 2).

The `CollisionDetector` trait:

```rust
pub trait CollisionDetector: Send + Sync {
    fn shares_edge(&self, a: &str, b: &str) -> bool;
}
```

When a `dyn CollisionDetector` is supplied to `assess()`, the following additional
check runs for `IndependentValidator` records where both `submitter_peer_id` and
`validator_peer_id` are `Some` and distinct (i.e., self-validation guard has
already passed):

> If `detector.shares_edge(submitter, validator)` returns `true` →
> `Err(EvidenceAdmissibilityError::Collusion { submitter_peer_id, validator_peer_id })`.

`NoOpCollisionDetector` (also in `urace-p2p`) always returns `false` and is the
default for single-node mode, preserving backward compatibility.

**Note:** the `assess()` method signature as currently implemented takes
`validator_peer_id: Option<&str>` but does not yet accept a `CollisionDetector`
parameter — that parameter addition is part of the Sprint 2 Phase 2 work. Until
it lands, collusion detection is not active.

---

## What "inadmissible" means downstream

An inadmissible evidence set blocks two downstream paths:

1. **Reconciliation Engine stage 4** — `ReconciliationVerdict::Rejected { stage: Evidence }`
   is returned; the work result is not accepted.

2. **`AcceptedStateResolver::accept_candidate()`** — guard 2 calls
   `EvidenceAdmissibilityPipeline::strongest_source()` and returns
   `Err(NoAdmissibleEvidence)` when the set is `ExecutorClaim`-only.

An inadmissible result cannot advance `AcceptedProductState.seq` and cannot
trigger UCR minting (`score_delta` will be zero or negative because no qualified
acceptance occurred).
