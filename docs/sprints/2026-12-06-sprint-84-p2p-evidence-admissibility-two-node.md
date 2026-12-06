# Sprint 84 — P2P evidence admissibility in two-node context

**Date:** 2026-12-06
**Status:** Planned

## Goal

A P2P borrow result passes through the `EvidenceAdmissibilityPipeline` before acceptance. The pipeline requires at least one `ExecutorClaim` and optionally a `DeterministicTest` record. A two-node test asserts the pipeline accepts results with a valid `sandbox_hash`.

## Background

`EvidenceAdmissibilityPipeline` in `core/crates/urace-qualification/src/evidence_admissibility.rs` is called in `work_dispatch.rs:473–499` during the P2P result handling path. It constructs `EvidenceRecord` entries from `remote_result` and calls `ctx.reconciliation_gateway.evaluate(...)`.

The pipeline requires:
- `EvidenceSourceType::ExecutorClaim` — the submitting peer's claim.
- `EvidenceSourceType::DeterministicTest` — a reproducible hash (sandbox hash).

Sprint 75 adds `sandbox_hash` computation to `serve_request`. Sprint 84 wires the two together: a borrow result with a valid `sandbox_hash` should pass the pipeline.

## Gap

1. No test verifies that a P2P result with both `ExecutorClaim` and `DeterministicTest` evidence passes the pipeline.
2. No test verifies that a result with only `ExecutorClaim` (no sandbox hash) is accepted with lower confidence.
3. `PeerReconciliationGateway::evaluate` is called but its acceptance threshold logic is not tested in the two-node context.

## Changes required

### `core/crates/urace-qualification/tests/evidence_two_node.rs` (new)

```
Test: evidence_pipeline_accepts_with_sandbox_hash
1. Create two EvidenceRecord entries:
   a. ExecutorClaim { work_id = "task-1", source_hash = "abc", submitter = "peer-b" }
   b. DeterministicTest { work_id = "task-1", source_hash = "abc", submitter = "peer-b" }
2. Run EvidenceAdmissibilityPipeline::evaluate(&records).
3. Assert pipeline returns Ok(accepted).

Test: evidence_pipeline_accepts_executor_claim_only
1. Single ExecutorClaim record.
2. Assert pipeline returns Ok with lower confidence (not Err).

Test: evidence_pipeline_rejects_no_evidence
1. Empty records.
2. Assert pipeline returns Err(EvidenceAdmissibilityError::InsufficientEvidence).
```

### `core/crates/urace-qualification/src/evidence_admissibility.rs`

Verify the pipeline's minimum requirement: at least one `ExecutorClaim`. If the current code requires two records, relax to one for standalone mode and two for P2P mode.

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

After Sprint 75 wires `sandbox_hash` computation, verify the evidence record construction at line 490 uses `EvidenceSourceType::DeterministicTest` for the sandbox hash.

## Acceptance criteria

```sh
cargo test -p urace-qualification -- evidence_two_node
# all three evidence tests pass

cargo test  # workspace green
```

## Dependencies

Sprint 75 (sandbox_hash in serve_request), Sprint 48 (multi-attestation)
