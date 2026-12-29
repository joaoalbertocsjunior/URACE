use rust_decimal::Decimal;
use sha2::{Digest, Sha256};
use urace_governance::{
    ReconciliationEngine, ReconciliationInput, ReconciliationStage, ReconciliationVerdict,
};
use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};
use urace_state::accepted_state::AcceptedProductState;

fn make_state(baseline: &str) -> AcceptedProductState {
    AcceptedProductState {
        product_state_id: "pid-1".to_string(),
        baseline_commit_hash: baseline.to_string(),
        active_intent_revision: "rev-1".to_string(),
        accepted_contributions: Vec::new(),
        pending_candidates: Vec::new(),
        last_updated_secs: 0,
        seq: 0,
    }
}

fn det_evidence(work_id: &str) -> EvidenceRecord {
    let hash = hex::encode(Sha256::digest(format!("payload-{work_id}").as_bytes()));
    EvidenceRecord::new(work_id, SourceType::DeterministicTest, hash, 0)
}

fn valid_input(baseline: &str) -> ReconciliationInput {
    let artifact = hex::encode(Sha256::digest(b"artifact"));
    ReconciliationInput {
        work_id: "work-1".to_string(),
        baseline_commit_hash: baseline.to_string(),
        authority_grant_id: "grant-1".to_string(),
        authority_grant_expires_secs: u64::MAX,
        artifact_hash: artifact,
        evidence_records: vec![det_evidence("work-1")],
        active_intent_revision: "rev-1".to_string(),
        claimed_intent_revision: "rev-1".to_string(),
        reserved_budget_usd: Decimal::new(999_999, 0),
        actual_cost_usd: Decimal::ZERO,
        quality_score: 0.9,
    }
}

#[test]
fn reconciliation_rejects_stale_baseline() {
    let engine = ReconciliationEngine::new(0.5);
    let state = make_state("current-hash");
    let mut input = valid_input("current-hash");
    input.baseline_commit_hash = "STALE-HASH".to_string();

    let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
    assert!(
        matches!(
            verdict,
            ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Baseline,
                ..
            }
        ),
        "stale baseline must produce Rejected(Baseline), got {verdict:?}"
    );
}

#[test]
fn reconciliation_accepts_valid_input() {
    let engine = ReconciliationEngine::new(0.5);
    let state = make_state("current-hash");
    let input = valid_input("current-hash");

    let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
    assert!(
        matches!(verdict, ReconciliationVerdict::Accepted),
        "valid input must produce Accepted, got {verdict:?}"
    );
}

#[test]
fn reconciliation_rejects_executor_claim_only_evidence() {
    let engine = ReconciliationEngine::new(0.5);
    let state = make_state("h1");
    let mut input = valid_input("h1");
    input.evidence_records = vec![EvidenceRecord::new(
        "work-1",
        SourceType::ExecutorClaim,
        "hash1",
        0,
    )];

    let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
    assert!(
        matches!(
            verdict,
            ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Evidence,
                ..
            }
        ),
        "executor-claim-only must produce Rejected(Evidence), got {verdict:?}"
    );
}
