use sha2::{Digest, Sha256};
use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};
use urace_state::accepted_state::{
    AcceptedProductState, AcceptedStateError, AcceptedStateResolver,
};

fn fresh_resolver() -> AcceptedStateResolver {
    AcceptedStateResolver::new(AcceptedProductState {
        product_state_id: uuid::Uuid::now_v7().to_string(),
        baseline_commit_hash: "base-1".to_string(),
        active_intent_revision: "rev-1".to_string(),
        accepted_contributions: Vec::new(),
        pending_candidates: Vec::new(),
        last_updated_secs: 0,
        seq: 0,
    })
}

fn det_evidence(work_id: &str) -> EvidenceRecord {
    let hash = hex::encode(Sha256::digest(format!("payload-{work_id}").as_bytes()));
    EvidenceRecord::new(work_id, SourceType::DeterministicTest, hash, 0)
}

#[test]
fn accepted_state_requires_quality_gate() {
    let resolver = fresh_resolver();
    let cid = resolver
        .register_candidate("w-1".to_string(), vec![])
        .unwrap();
    let err = resolver
        .accept_candidate(&cid, false, &[det_evidence("w-1")], 0.9)
        .unwrap_err();
    assert!(matches!(err, AcceptedStateError::QualityGateNotPassed));
    assert_eq!(
        resolver.snapshot().seq,
        0,
        "seq must not advance on gate rejection"
    );
}

#[test]
fn accepted_state_rejects_executor_claim_only() {
    let resolver = fresh_resolver();
    let cid = resolver
        .register_candidate("w-2".to_string(), vec![])
        .unwrap();
    let claim = EvidenceRecord::new("w-2", SourceType::ExecutorClaim, "hash1", 0);
    let err = resolver
        .accept_candidate(&cid, true, &[claim], 0.9)
        .unwrap_err();
    assert!(matches!(err, AcceptedStateError::NoAdmissibleEvidence(_)));
    assert_eq!(
        resolver.snapshot().seq,
        0,
        "seq must not advance on evidence rejection"
    );
}

#[test]
fn accepted_state_advances_on_valid_evidence() {
    let resolver = fresh_resolver();
    let cid = resolver
        .register_candidate("w-3".to_string(), vec![])
        .unwrap();
    let snap = resolver
        .accept_candidate(&cid, true, &[det_evidence("w-3")], 0.85)
        .unwrap();
    assert_eq!(snap.seq, 1);
    assert_eq!(snap.accepted_contributions.len(), 1);
    assert_eq!(snap.accepted_contributions[0].work_id, "w-3");
    assert!(snap.pending_candidates.is_empty());
}
