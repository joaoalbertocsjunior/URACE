use urace_qualification::evidence_admissibility::{
    EvidenceAdmissibilityError, EvidenceAdmissibilityPipeline, EvidenceRecord, SourceType,
};

fn rec(src: SourceType) -> EvidenceRecord {
    EvidenceRecord::new("work-1", src, "deadbeef", 0)
}

#[test]
fn evidence_executor_claim_only_rejected() {
    let result = EvidenceAdmissibilityPipeline::strongest_source(&[rec(SourceType::ExecutorClaim)]);
    assert!(
        matches!(result, Err(EvidenceAdmissibilityError::ExecutorClaimOnly)),
        "executor-claim-only must return ExecutorClaimOnly error"
    );
}

#[test]
fn evidence_deterministic_test_accepted() {
    let result =
        EvidenceAdmissibilityPipeline::strongest_source(&[rec(SourceType::DeterministicTest)]);
    assert!(
        matches!(result, Ok(SourceType::DeterministicTest)),
        "DeterministicTest record must be accepted"
    );
}

#[test]
fn evidence_mixed_returns_strongest() {
    let records = vec![
        rec(SourceType::ExecutorClaim),
        rec(SourceType::DeterministicTest),
    ];
    let result = EvidenceAdmissibilityPipeline::strongest_source(&records).unwrap();
    assert_eq!(
        result,
        SourceType::DeterministicTest,
        "mixed set must return DeterministicTest"
    );
}

#[test]
fn evidence_empty_set_rejected() {
    let result = EvidenceAdmissibilityPipeline::strongest_source(&[]);
    assert!(
        matches!(result, Err(EvidenceAdmissibilityError::ExecutorClaimOnly)),
        "empty evidence set must return ExecutorClaimOnly"
    );
}
