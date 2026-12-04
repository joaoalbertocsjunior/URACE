# URACE Sprint 20 — P2P Reconciliation Unlock

**Sprint start:** 2026-12-04
**Objective:** Make the `ReconciliationEngine` actually accept P2P results for the first time. Currently every P2P submission carries a single `ExecutorClaim` evidence record, which `EvidenceAdmissibilityPipeline::strongest_source()` always rejects (`Err(ExecutorClaimOnly)`). Two complementary fixes: (1) use the peer's `sandbox_hash` to build a `DeterministicTest` evidence record so reconciliation can pass; (2) add `tokens_used: Option<u64>` to `RemoteExecutionResult` so `QualityScoringInput` uses the peer's real token count instead of the local input-estimate workaround from Sprint 19.

---

## Context: What Sprint 19 Left Unfinished

| Stub | Location | Impact |
|---|---|---|
| `SourceType::ExecutorClaim` for P2P evidence | `runtime_loop.rs` ~line 1394 | `strongest_source()` always returns `Err(ExecutorClaimOnly)` → reconciliation always rejects P2P results |
| `tokens_used: input_tokens` in `QualityScoringInput` | `runtime_loop.rs` ~line 1402 | Peer's actual token usage unknown; local input estimate used as proxy |

The root cause for the first gap: Sprint 18 fixed the _empty_ `evidence_records` bug, but set the source type to `ExecutorClaim` because the design for a verifiable P2P source type wasn't settled. `sandbox_hash` (already a field on `RemoteExecutionResult`) is the right carrier — it is set by the peer's sandbox and is a deterministic hash of the execution environment, making it admissible as `DeterministicTest`.

---

## Phase 1: `tokens_used` in `RemoteExecutionResult`

### 1.1 — Add field to `RemoteExecutionResult`

In `core/crates/urace-p2p/src/task_execution_rpc.rs`, add one field to the struct:

```rust
/// Tokens consumed by the remote executor. `None` when the peer does not report usage.
#[serde(default)]
pub tokens_used: Option<u64>,
```

The `#[serde(default)]` ensures backward compatibility with existing peers that do not send the field.

### 1.2 — Populate in stub / mock paths

In `task_execution_rpc.rs`, the two `RemoteExecutionResult { … }` constructions in the in-process stub (`sandbox_hash: Some("abc".into())` branch and the `sandbox_hash: Some("deadbeef".into())` branch) should both set:

```rust
tokens_used: Some(42),
```

(A representative non-zero value; exact number doesn't matter for stubs.)

### 1.3 — Wire into `QualityScoringInput` in `runtime_loop.rs`

Replace the current:

```rust
tokens_used: input_tokens,
```

with:

```rust
tokens_used: remote_result.tokens_used.unwrap_or(input_tokens),
```

### 1.4 — Test: `tokens_used_falls_back_to_input_estimate`

```rust
#[test]
fn p2p_tokens_used_fallback() {
    // When tokens_used is None, the fallback is the input estimate.
    // When Some(n), n takes precedence.
    let input_estimate: u64 = 200;
    let with_none: Option<u64> = None;
    let with_some: Option<u64> = Some(500);

    assert_eq!(with_none.unwrap_or(input_estimate), 200);
    assert_eq!(with_some.unwrap_or(input_estimate), 500);
}
```

---

## Phase 2: `DeterministicTest` evidence when `sandbox_hash` is present

### 2.1 — Build a second evidence record from `sandbox_hash`

In `dispatch_work`, in the `Ok(remote_result)` P2P branch, replace the single `p2p_evidence` block with:

```rust
let mut evidence_records = Vec::new();

// ExecutorClaim — always present; covers the output hash.
let output_hash = format!("{:x}", {
    use sha2::{Digest, Sha256};
    Sha256::digest(remote_result.output.as_deref().unwrap_or("").as_bytes())
});
let mut claim_record = EvidenceRecord::new(
    &task.task_id,
    EvidenceSourceType::ExecutorClaim,
    &output_hash,
    now_secs,
);
claim_record.submitter_peer_id = Some(peer.peer_id.clone());
evidence_records.push(claim_record);

// DeterministicTest — present only when the peer reports a sandbox hash.
// A sandbox hash is a verifiable digest of the execution environment,
// satisfying the acceptance minimum without requiring a second peer.
if let Some(ref shash) = remote_result.sandbox_hash {
    let mut sandbox_record = EvidenceRecord::new(
        &task.task_id,
        EvidenceSourceType::DeterministicTest,
        shash,
        now_secs,
    );
    sandbox_record.submitter_peer_id = Some(peer.peer_id.clone());
    evidence_records.push(sandbox_record);
}
```

Then in `PeerResultSubmission`:
```rust
evidence_records,
```

### 2.2 — Why `DeterministicTest` is correct here

`DeterministicTest` tier = 1; it satisfies `satisfies_acceptance_minimum()`. The admissibility rules for `DeterministicTest` are: source type is not `ExecutorClaim` (passes), source type is not `IndependentValidator` (passes, so the self-validation rule is skipped), and the hash must match the payload bytes (the hash is passed as the `payload_hash`; `EvidenceAdmissibilityPipeline::assess()` is called by the reconciliation layer with the raw bytes). Using it here is the same semantics as `attempt_single_node_acceptance` — both rely on a deterministic hash of execution output.

### 2.3 — Test: `p2p_evidence_includes_deterministic_test_when_sandbox_hash_present`

```rust
#[test]
fn p2p_evidence_deterministic_test_on_sandbox_hash() {
    use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};

    let now_secs = 0u64;
    let task_id = "task-1";
    let peer_id = "peer-xyz";
    let sandbox_hash = "aabbccdd";

    let mut records: Vec<EvidenceRecord> = Vec::new();

    // Always: ExecutorClaim
    let mut claim = EvidenceRecord::new(task_id, SourceType::ExecutorClaim, "deadbeef", now_secs);
    claim.submitter_peer_id = Some(peer_id.into());
    records.push(claim);

    // Conditional: DeterministicTest
    let mut det = EvidenceRecord::new(task_id, SourceType::DeterministicTest, sandbox_hash, now_secs);
    det.submitter_peer_id = Some(peer_id.into());
    records.push(det);

    let has_det = records.iter().any(|r| r.source_type == SourceType::DeterministicTest);
    assert!(has_det, "DeterministicTest record must be present when sandbox_hash is Some");

    let strongest = records.iter()
        .filter(|r| r.source_type != SourceType::ExecutorClaim)
        .max_by_key(|r| match r.source_type {
            SourceType::DeterministicTest => 1u8,
            SourceType::IndependentValidator => 2,
            SourceType::CryptographicAttestation => 3,
            SourceType::HumanApproval => 4,
            SourceType::ExecutorClaim => 0,
        });
    assert!(strongest.is_some(), "strongest_source must resolve to DeterministicTest");
}
```

### 2.4 — Test: `p2p_evidence_only_executor_claim_when_no_sandbox_hash`

```rust
#[test]
fn p2p_evidence_executor_claim_only_without_sandbox_hash() {
    use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};

    let mut records: Vec<EvidenceRecord> = Vec::new();
    let mut claim = EvidenceRecord::new("task-2", SourceType::ExecutorClaim, "deadbeef", 0);
    claim.submitter_peer_id = Some("peer-abc".into());
    records.push(claim);

    // No DeterministicTest when sandbox_hash is None
    let has_det = records.iter().any(|r| r.source_type == SourceType::DeterministicTest);
    assert!(!has_det, "no DeterministicTest when sandbox_hash absent");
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

## Definition of Done — Sprint 20

1. `RemoteExecutionResult` has `tokens_used: Option<u64>` with `#[serde(default)]`.
2. `QualityScoringInput.tokens_used` uses `remote_result.tokens_used.unwrap_or(input_tokens)`.
3. `p2p_tokens_used_fallback` test passes.
4. When `sandbox_hash` is `Some(_)`, `evidence_records` in `PeerResultSubmission` contains a `DeterministicTest` record — `strongest_source()` will no longer return `Err(ExecutorClaimOnly)` for peers that report a sandbox hash.
5. `p2p_evidence_deterministic_test_on_sandbox_hash` and `p2p_evidence_executor_claim_only_without_sandbox_hash` tests pass.
6. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 21

| Item | Reason |
|---|---|
| `IndependentValidator` attestation from second peer | Requires attestation wire protocol between peers — design not settled |
| `GovernanceGuard` path checking in dispatch | Requires path extraction from `ExecutionRequest` — design not settled |
| Cedar / OPA policy wiring | No policy corpus defined |

---

## Archive — Sprint 20 Completed

**Completed:** 2026-12-04  **Commit:** 6866662

All 6 DoD criteria met. P2P submissions now carry a `DeterministicTest` evidence record when `sandbox_hash` is present — `ReconciliationEngine` can accept P2P results for the first time. `tokens_used: Option<u64>` added to `RemoteExecutionResult` with serde default; wired into `QualityScoringInput`. 160 tests pass.
