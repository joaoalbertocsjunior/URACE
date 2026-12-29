#![allow(deprecated)]
use sha2::{Digest, Sha256};
use std::sync::Arc;
use urace_authority::GovernanceGuard;
use urace_ledger::{AcceptanceRewardEngine, CreditLedger};
use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};
use urace_state::accepted_state_store::AcceptedStateStore;

const HMAC_KEY: [u8; 32] = *b"ucr-economy-test-key-32bytes----";

fn det_evidence(work_id: &str) -> EvidenceRecord {
    let hash = hex::encode(Sha256::digest(format!("det-payload-{work_id}").as_bytes()));
    EvidenceRecord::new(work_id, SourceType::DeterministicTest, hash, 0)
}

fn exec_claim_evidence(work_id: &str) -> EvidenceRecord {
    let hash = hex::encode(Sha256::digest(format!("exec-payload-{work_id}").as_bytes()));
    EvidenceRecord::new(work_id, SourceType::ExecutorClaim, hash, 0)
}

fn make_engine_and_ledger(dir: &std::path::Path) -> (Arc<CreditLedger>, AcceptanceRewardEngine) {
    let ledger = Arc::new(
        CreditLedger::open(dir.join("credit.jsonl"), HMAC_KEY).expect("open credit ledger"),
    );
    let engine = AcceptanceRewardEngine::new(
        Arc::clone(&ledger),
        urace_economics::DEFAULT_MAX_SUPPLY_UCR,
        1_000_000,
    );
    (ledger, engine)
}

#[test]
fn acceptance_mints_ucr() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (credit_ledger, engine) = make_engine_and_ledger(tmp.path());

    let store =
        AcceptedStateStore::with_reward_engine(tmp.path().join("state.json"), Arc::new(engine))
            .expect("open state store");

    let ev = det_evidence("work-mint");
    let cid = store
        .register_candidate("work-mint".to_string(), vec![ev.evidence_id.clone()])
        .expect("register");

    store
        .accept_candidate(&cid, true, &[ev], 0.9, Some("peer-1"), 0.3)
        .expect("accept");

    let balance = credit_ledger.balance("peer-1").expect("balance");
    assert!(
        balance > 0,
        "acceptance with positive score delta must mint UCR, got balance={balance}"
    );
}

#[test]
fn rejection_mints_nothing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (credit_ledger, engine) = make_engine_and_ledger(tmp.path());

    let store =
        AcceptedStateStore::with_reward_engine(tmp.path().join("state.json"), Arc::new(engine))
            .expect("open state store");

    let ev = det_evidence("work-reject");
    let cid = store
        .register_candidate("work-reject".to_string(), vec![ev.evidence_id.clone()])
        .expect("register");

    // quality_gate_passed=false → Err; reward engine never fires
    let result = store.accept_candidate(&cid, false, &[ev], 0.9, Some("peer-1"), 0.3);
    assert!(result.is_err(), "rejected acceptance must return Err");

    let balance = credit_ledger.balance("peer-1").expect("balance");
    assert_eq!(balance, 0, "rejected acceptance must not mint UCR");
}

#[test]
fn no_evidence_mints_nothing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (credit_ledger, engine) = make_engine_and_ledger(tmp.path());

    let store =
        AcceptedStateStore::with_reward_engine(tmp.path().join("state.json"), Arc::new(engine))
            .expect("open state store");

    let ev = exec_claim_evidence("work-noev");
    let cid = store
        .register_candidate("work-noev".to_string(), vec![ev.evidence_id.clone()])
        .expect("register");

    // Only ExecutorClaim evidence → Err(NoAdmissibleEvidence); reward engine never fires
    let result = store.accept_candidate(&cid, true, &[ev], 0.9, Some("peer-1"), 0.3);
    assert!(
        result.is_err(),
        "executor-claim-only evidence must return Err"
    );

    let balance = credit_ledger.balance("peer-1").expect("balance");
    assert_eq!(balance, 0, "inadmissible evidence must not mint UCR");
}

#[test]
fn ucr_balance_does_not_bypass_authority() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (credit_ledger, engine) = make_engine_and_ledger(tmp.path());

    let store =
        AcceptedStateStore::with_reward_engine(tmp.path().join("state.json"), Arc::new(engine))
            .expect("open state store");

    // Accumulate UCR via multiple acceptances.
    for i in 0..3u32 {
        let work_id = format!("work-auth-{i}");
        let ev = det_evidence(&work_id);
        let cid = store
            .register_candidate(work_id.clone(), vec![ev.evidence_id.clone()])
            .expect("register");
        let _ = store.accept_candidate(&cid, true, &[ev], 0.9, Some("peer-auth"), 0.3);
    }

    let balance = credit_ledger.balance("peer-auth").expect("balance");
    assert!(balance >= 0, "UCR balance must be non-negative");

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let err = GovernanceGuard::check_path("intent", None, now, None)
        .expect_err("intent path must remain protected regardless of UCR balance");

    assert!(
        matches!(
            err,
            urace_authority::GovernanceGuardError::ProtectedPath { .. }
        ),
        "expected ProtectedPath error, got: {err}"
    );
}
