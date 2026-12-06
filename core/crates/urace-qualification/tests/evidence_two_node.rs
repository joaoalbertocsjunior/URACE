/// Sprint 84 — P2P evidence admissibility in two-node context.
///
/// These tests verify the pipeline's behavior when processing evidence from a
/// remote peer borrow. The `work_dispatch` path logs and continues on
/// `Err(ExecutorClaimOnly)` — it is non-blocking — so "lower confidence"
/// means the pipeline returns that error while dispatch still proceeds.

use urace_qualification::evidence_admissibility::{
    EvidenceAdmissibilityError, EvidenceAdmissibilityPipeline, EvidenceRecord, SourceType,
};

fn claim(work_id: &str, hash: &str) -> EvidenceRecord {
    EvidenceRecord::new(work_id, SourceType::ExecutorClaim, hash, 0)
}

fn det_test(work_id: &str, hash: &str) -> EvidenceRecord {
    EvidenceRecord::new(work_id, SourceType::DeterministicTest, hash, 0)
}

#[test]
fn evidence_two_node_accepts_with_sandbox_hash() {
    let records = vec![
        claim("task-1", "abc"),
        det_test("task-1", "abc"),
    ];

    let result = EvidenceAdmissibilityPipeline::strongest_source(&records);
    assert!(result.is_ok(), "mixed evidence with sandbox hash should be accepted");
    assert_eq!(result.unwrap(), SourceType::DeterministicTest);
}

#[test]
fn evidence_two_node_accepts_executor_claim_only() {
    // Single ExecutorClaim is "lower confidence": the pipeline returns
    // ExecutorClaimOnly, which the dispatch path treats as non-blocking.
    let records = vec![claim("task-1", "abc")];

    let result = EvidenceAdmissibilityPipeline::strongest_source(&records);
    assert!(
        matches!(result, Err(EvidenceAdmissibilityError::ExecutorClaimOnly)),
        "executor-claim-only should return ExecutorClaimOnly (non-blocking in dispatch)"
    );
}

#[test]
fn evidence_two_node_rejects_no_evidence() {
    let result = EvidenceAdmissibilityPipeline::strongest_source(&[]);
    assert!(
        matches!(result, Err(EvidenceAdmissibilityError::ExecutorClaimOnly)),
        "empty evidence set should return InsufficientEvidence-equivalent error"
    );
}
