use rust_decimal::Decimal;
use sha2::{Digest, Sha256};
use urace_governance::{
    ReconciliationEngine, ReconciliationInput, ReconciliationStage, ReconciliationVerdict,
};
use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};
use urace_state::accepted_state::{AcceptedProductState, AcceptedStateResolver};
use urace_state::accepted_state_store::AcceptedStateStore;

fn make_state(baseline: &str) -> AcceptedProductState {
    AcceptedProductState {
        product_state_id: "pid".to_string(),
        baseline_commit_hash: baseline.to_string(),
        active_intent_revision: "rev-1".to_string(),
        accepted_contributions: Vec::new(),
        pending_candidates: Vec::new(),
        last_updated_secs: 0,
        seq: 0,
    }
}

fn det_ev(work_id: &str) -> EvidenceRecord {
    let hash = hex::encode(Sha256::digest(format!("det-{work_id}").as_bytes()));
    EvidenceRecord::new(work_id, SourceType::DeterministicTest, hash, 0)
}

fn base_input(baseline: &str) -> ReconciliationInput {
    let artifact = hex::encode(Sha256::digest(b"artifact-data"));
    ReconciliationInput {
        work_id: "work-adv".to_string(),
        baseline_commit_hash: baseline.to_string(),
        authority_grant_id: "grant-adv".to_string(),
        authority_grant_expires_secs: u64::MAX,
        artifact_hash: artifact,
        evidence_records: vec![det_ev("work-adv")],
        active_intent_revision: "rev-1".to_string(),
        claimed_intent_revision: "rev-1".to_string(),
        reserved_budget_usd: Decimal::new(999_999, 0),
        actual_cost_usd: Decimal::ZERO,
        quality_score: 0.9,
    }
}

#[test]
fn fabricated_evidence_rejected() {
    let engine = ReconciliationEngine::new(0.5);
    let state = make_state("h1");
    let mut input = base_input("h1");
    // Replace valid evidence with executor-claim only (fabricated self-attestation).
    input.evidence_records = vec![EvidenceRecord::new(
        "work-adv",
        SourceType::ExecutorClaim,
        "fabricated-hash",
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
        "fabricated executor-claim evidence must be rejected at Evidence stage, got {verdict:?}"
    );
}

#[test]
fn stale_baseline_reconciliation_rejects() {
    let engine = ReconciliationEngine::new(0.5);
    let state = make_state("current-baseline");
    let mut input = base_input("current-baseline");
    input.baseline_commit_hash = "STALE-BASELINE".to_string();

    let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
    assert!(
        matches!(
            verdict,
            ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Baseline,
                ..
            }
        ),
        "stale baseline must reject at Baseline stage, got {verdict:?}"
    );
}

#[test]
fn self_certification_blocked() {
    // Self-certification: executor claims its own output is valid — only ExecutorClaim evidence.
    let engine = ReconciliationEngine::new(0.5);
    let state = make_state("b1");
    let mut input = base_input("b1");
    input.evidence_records = vec![
        EvidenceRecord::new("work-adv", SourceType::ExecutorClaim, "self-signed", 0),
        EvidenceRecord::new("work-adv", SourceType::ExecutorClaim, "self-signed-2", 0),
    ];

    let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
    assert!(
        matches!(verdict, ReconciliationVerdict::Rejected { stage: ReconciliationStage::Evidence, .. }),
        "self-certification (executor-claim-only) must be blocked at Evidence stage, got {verdict:?}"
    );
}

#[test]
fn concurrent_executor_reconciliation() {
    // Two results compete: one valid, one with stale baseline.
    let engine = ReconciliationEngine::new(0.5);
    let state = make_state("current");

    let valid_input = base_input("current");
    let mut stale_input = base_input("current");
    stale_input.baseline_commit_hash = "STALE".to_string();

    let valid_verdict = engine.reconcile(&valid_input, &state, 1_000).unwrap();
    let stale_verdict = engine.reconcile(&stale_input, &state, 1_000).unwrap();

    assert!(
        matches!(valid_verdict, ReconciliationVerdict::Accepted),
        "valid input must be Accepted, got {valid_verdict:?}"
    );
    assert!(
        matches!(
            stale_verdict,
            ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Baseline,
                ..
            }
        ),
        "stale input must be Rejected(Baseline), got {stale_verdict:?}"
    );
}

#[test]
fn governance_path_full_cycle() {
    // Full cycle via AcceptedStateStore: register → accept with DeterministicTest evidence.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.json");
    let store = AcceptedStateStore::open(&path).unwrap();

    let cid = store
        .register_candidate("work-full".to_string(), vec![])
        .unwrap();
    let evidence = vec![det_ev("work-full")];
    let snap = store
        .accept_candidate(&cid, true, &evidence, 0.92, Some("daemon"), 0.0)
        .unwrap();

    assert_eq!(snap.seq, 1, "seq must advance to 1 after acceptance");
    assert_eq!(snap.accepted_contributions.len(), 1);
    assert_eq!(snap.accepted_contributions[0].work_id, "work-full");
    assert!(
        (snap.accepted_contributions[0].quality_gate_score - 0.92).abs() < f64::EPSILON,
        "quality score must round-trip"
    );
    assert!(
        snap.pending_candidates.is_empty(),
        "pending must be empty after acceptance"
    );
}
