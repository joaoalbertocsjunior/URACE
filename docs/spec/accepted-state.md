# Accepted State

`AcceptedStateResolver` in `core/crates/urace-state/src/accepted_state.rs` owns
the canonical product state. It is the only path through which the accepted state
may advance.

---

## `git HEAD` is NOT canonical state

The git repository HEAD reflects the last committed revision. It is not canonical.
Canonical state is whatever `AcceptedStateResolver` holds at runtime. The two can
diverge. `AcceptedStateResolver::is_valid_baseline(commit_hash)` lets callers
confirm that a commit hash matches the recorded baseline before dispatching work
to an executor; mismatched baselines are rejected at Reconciliation Engine stage 1.

---

## `AcceptedProductState` schema

| Field | Type | Description |
|---|---|---|
| `product_state_id` | `String` (uuid v7) | Updated on every accepted-state advance |
| `baseline_commit_hash` | `String` | Git commit hash the accepted state is anchored to |
| `active_intent_revision` | `String` | The intent revision currently governing work dispatch |
| `accepted_contributions` | `Vec<AcceptedContribution>` | All contributions promoted to accepted state |
| `pending_candidates` | `Vec<PendingCandidate>` | Registered but not yet accepted work items |
| `last_updated_secs` | `u64` | Unix timestamp of last state mutation |
| `seq` | `u64` | Monotonically increasing; a gap signals tampering |

### `AcceptedContribution`

| Field | Type | Description |
|---|---|---|
| `contribution_id` | `String` (uuid v7) | Unique identifier |
| `work_id` | `String` | Work item identifier |
| `accepted_at_secs` | `u64` | Unix timestamp of acceptance |
| `evidence_record_ids` | `Vec<String>` | IDs of the admissible evidence that qualified this contribution |
| `quality_gate_score` | `f64` | Score recorded at acceptance time |

### `PendingCandidate`

| Field | Type | Description |
|---|---|---|
| `candidate_id` | `String` (uuid v7) | Unique identifier; returned by `register_candidate()` |
| `work_id` | `String` | Work item identifier |
| `submitted_at_secs` | `u64` | Unix timestamp of registration |
| `evidence_record_ids` | `Vec<String>` | Evidence IDs associated with this candidate |

---

## `AcceptedStateResolver` invariants

Two pre-mutation guards are checked inside `accept_candidate()` before any state
is mutated:

**Guard 1 — quality gate.**
`quality_gate_passed` must be `true`. Violation returns
`Err(AcceptedStateError::QualityGateNotPassed)`. State is not touched.

**Guard 2 — admissibility.**
`evidence_records` must include at least one record where
`source_type != ExecutorClaim`, verified via
`EvidenceAdmissibilityPipeline::strongest_source()`. Violation returns
`Err(AcceptedStateError::NoAdmissibleEvidence)`. State is not touched.

Both guards must pass before the mutex is acquired and state is mutated. This
ensures that an observer cannot see a partial state advance.

---

## `register_candidate()` → `accept_candidate()` lifecycle

```
register_candidate(work_id, evidence_record_ids)
  → adds PendingCandidate to pending_candidates
  → returns candidate_id (uuid v7)

accept_candidate(candidate_id, quality_gate_passed, evidence_records, quality_score)
  → Guard 1: quality_gate_passed == true
  → Guard 2: strongest_source(evidence_records) != Err(ExecutorClaimOnly)
  → removes PendingCandidate from pending_candidates
  → appends AcceptedContribution to accepted_contributions
  → seq += 1
  → last_updated_secs = now()
  → product_state_id = new uuid v7
  → returns snapshot of updated AcceptedProductState
```

A candidate that fails either guard remains in `pending_candidates`. It can be
retried with corrected inputs or removed explicitly.

---

## seq monotonic tamper detection

`AcceptedProductState.seq` starts at 0 and increments by exactly 1 on each call
to `accept_candidate()`. It is never decremented or reset.

A seq gap in a loaded state file (e.g., seq jumps from 3 to 7 on reload) indicates
that:

- The state file was edited outside of `AcceptedStateResolver`.
- A prior crash left an intermediate file.
- The file was replaced or truncated.

**What to do:** treat the state as untrusted. Restore from a known-good checkpoint
or re-derive state from the HMAC-chained JSONL ledger in `state/`. Do not silently
advance from a discontinuous seq.

The same detection mechanism applies to cost and credit totals in `state_reader.rs`
via the `seq_monotonic` field on `CostTotals`/`CreditTotals`.

---

## Serialisation and crash recovery

`AcceptedProductState` serialises to and from JSON via `serde_json`. All fields
round-trip without loss:

- `uuid v7` strings are stored as plain strings and round-trip exactly.
- `u64` timestamps fit within JSON number precision.
- `f64` quality scores serialise with `serde_json`'s `float_roundtrip` feature
  (enabled in `Cargo.toml`).
- `Vec` fields serialise as JSON arrays; empty vecs serialise as `[]`.

On restart, `AcceptedStateResolver::load_or_create(path, baseline, intent)`:

- If the file exists and parses correctly: restores the exact state.
- If the file exists but cannot be parsed: returns `Err(Serialization)` — the
  caller decides whether to abort or reset.
- If the file does not exist: creates a fresh state with `seq = 0`.

The persisted file is at `state/accepted_state.json` (gitignored). It is written
atomically via `std::fs::write()` over the existing file; on a crash mid-write the
previous file may be incomplete. Use a WAL or atomic rename in production deployments
if crash-safe persistence is required.
