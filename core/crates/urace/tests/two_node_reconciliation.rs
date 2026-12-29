//! Phase 3 — Two-node reconciliation path integration tests.
//!
//! Proves that a remote peer's result can be admitted, reconciled, or rejected
//! without any live network connection.

use rust_decimal::Decimal;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use urace_governance::{
    peer_reconciliation::{PeerReconciliationError, PeerReconciliationGateway},
    peer_result::PeerResultSubmission,
    ReconciliationEngine, ReconciliationStage, ReconciliationVerdict,
};
use urace_p2p::{AdmissionDecision, PeerAdmissionContract, PeerAdmissionError, QuarantineToken};
use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};
use urace_state::accepted_state::AcceptedProductState;

// ── MockAdmissionAdapter ──────────────────────────────────────────────────────

/// Simple mock — returns `Admitted`, `Denied`, or `Quarantined` based on
/// the `mode` passed at construction. No external state required.
enum MockMode {
    Admit,
    Deny,
    Quarantine,
}

struct MockAdmissionAdapter {
    mode: MockMode,
}

impl MockAdmissionAdapter {
    fn always_admit() -> Self {
        Self {
            mode: MockMode::Admit,
        }
    }
    fn always_deny() -> Self {
        Self {
            mode: MockMode::Deny,
        }
    }
    fn always_quarantine() -> Self {
        Self {
            mode: MockMode::Quarantine,
        }
    }
}

impl PeerAdmissionContract for MockAdmissionAdapter {
    fn evaluate(
        &self,
        _peer_id: &str,
        _peer_addr: &str,
        _collateral_ucr: u128,
        _now_unix: u64,
    ) -> AdmissionDecision {
        match self.mode {
            MockMode::Admit => AdmissionDecision::Admitted,
            MockMode::Deny => AdmissionDecision::Denied {
                reason: "mock denial".into(),
            },
            MockMode::Quarantine => AdmissionDecision::Quarantined {
                token_id: "mock-token-id".into(),
            },
        }
    }

    fn quarantine(&self, peer_id: &str) -> QuarantineToken {
        QuarantineToken {
            token_id: "mock-token".into(),
            peer_id: peer_id.to_string(),
            issued_at_secs: 0,
        }
    }

    fn revoke(&self, _token: QuarantineToken) -> Result<(), PeerAdmissionError> {
        Ok(())
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn make_submission(peer_id: &str, baseline: &str) -> PeerResultSubmission {
    let evidence = EvidenceRecord::new(
        "work-p3-1",
        SourceType::DeterministicTest,
        sha256_hex(b"deterministic-test-payload"),
        0,
    );
    PeerResultSubmission {
        submitter_peer_id: peer_id.to_string(),
        work_id: "work-p3-1".to_string(),
        baseline_commit_hash: baseline.to_string(),
        artifact_hash: "cafebabe".to_string(),
        evidence_records: vec![evidence],
        claimed_intent_revision: "v1".to_string(),
        actual_cost_usd: Decimal::new(5, 0),
        quality_score: 0.8,
        submitted_at_secs: 1_000,
    }
}

fn fresh_accepted_state() -> AcceptedProductState {
    AcceptedProductState {
        product_state_id: uuid::Uuid::now_v7().to_string(),
        baseline_commit_hash: "abc123".to_string(),
        active_intent_revision: "v1".to_string(),
        accepted_contributions: Vec::new(),
        pending_candidates: Vec::new(),
        last_updated_secs: 0,
        seq: 0,
    }
}

fn gateway(admission: Arc<dyn PeerAdmissionContract>) -> PeerReconciliationGateway {
    PeerReconciliationGateway::new(ReconciliationEngine::new(0.75), admission)
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[test]
fn peer_submission_accepted() {
    let gw = gateway(Arc::new(MockAdmissionAdapter::always_admit()));
    let submission = make_submission("peer-alpha", "abc123");
    let state = fresh_accepted_state();

    let verdict = gw
        .evaluate(&submission, &state, 1_000)
        .expect("should not error");
    assert!(
        matches!(verdict, ReconciliationVerdict::Accepted),
        "admitted peer with matching baseline and DeterministicTest evidence must be Accepted, got {verdict:?}"
    );
}

#[test]
fn quarantined_peer_rejected() {
    let gw = gateway(Arc::new(MockAdmissionAdapter::always_quarantine()));
    let submission = make_submission("peer-quarantined", "abc123");
    let state = fresh_accepted_state();

    let err = gw
        .evaluate(&submission, &state, 1_000)
        .expect_err("quarantined peer must return Err");
    assert!(
        matches!(err, PeerReconciliationError::PeerQuarantined(_)),
        "expected PeerQuarantined, got {err:?}"
    );
}

#[test]
fn unadmitted_peer_rejected() {
    let gw = gateway(Arc::new(MockAdmissionAdapter::always_deny()));
    let submission = make_submission("peer-denied", "abc123");
    let state = fresh_accepted_state();

    let err = gw
        .evaluate(&submission, &state, 1_000)
        .expect_err("denied peer must return Err");
    assert!(
        matches!(err, PeerReconciliationError::PeerNotAdmitted(_)),
        "expected PeerNotAdmitted, got {err:?}"
    );
}

#[test]
fn peer_stale_baseline_rejected() {
    let gw = gateway(Arc::new(MockAdmissionAdapter::always_admit()));
    let submission = make_submission("peer-beta", "stale");
    let state = fresh_accepted_state(); // baseline_commit_hash = "abc123"

    let verdict = gw
        .evaluate(&submission, &state, 1_000)
        .expect("should not error");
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
