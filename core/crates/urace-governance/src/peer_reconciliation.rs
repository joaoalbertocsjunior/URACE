//! Two-node reconciliation gateway — Phase 3.
//!
//! Wraps `ReconciliationEngine` with an admission check so that only peers
//! whose `PeerAdmissionContract::evaluate()` returns `Admitted` can submit
//! results for reconciliation.

use crate::peer_result::PeerResultSubmission;
use crate::reconciliation::{
    ReconciliationEngine, ReconciliationError, ReconciliationInput, ReconciliationVerdict,
};
use std::sync::Arc;
use thiserror::Error;
use urace_p2p::{AdmissionDecision, PeerAdmissionContract};
use urace_state::accepted_state::AcceptedProductState;

#[derive(Debug, Error)]
pub enum PeerReconciliationError {
    #[error("peer '{0}' is not admitted")]
    PeerNotAdmitted(String),
    #[error("peer '{0}' is quarantined")]
    PeerQuarantined(String),
    #[error("reconciliation error: {0}")]
    ReconciliationFailed(#[from] ReconciliationError),
}

pub struct PeerReconciliationGateway {
    engine: ReconciliationEngine,
    admission: Arc<dyn PeerAdmissionContract>,
}

impl PeerReconciliationGateway {
    pub fn new(engine: ReconciliationEngine, admission: Arc<dyn PeerAdmissionContract>) -> Self {
        Self { engine, admission }
    }

    /// Reconcile a local execution result without peer admission check.
    ///
    /// Use this for local and OpenHands paths where there is no remote peer to admit.
    pub fn reconcile_local(
        &self,
        input: &ReconciliationInput,
        accepted_state: &AcceptedProductState,
        now_secs: u64,
    ) -> Result<ReconciliationVerdict, ReconciliationError> {
        self.engine.reconcile(input, accepted_state, now_secs)
    }

    pub fn evaluate(
        &self,
        submission: &PeerResultSubmission,
        accepted_state: &AcceptedProductState,
        now_secs: u64,
    ) -> Result<ReconciliationVerdict, PeerReconciliationError> {
        // 1. Admission check — peer_addr is unknown at gateway level; pass empty string.
        let decision = self.admission.evaluate(
            &submission.submitter_peer_id,
            "", // peer_addr — unknown at gateway level
            0,  // collateral — unknown at gateway level
            now_secs,
        );
        match decision {
            AdmissionDecision::Admitted => {}
            AdmissionDecision::Denied { .. } => {
                return Err(PeerReconciliationError::PeerNotAdmitted(
                    submission.submitter_peer_id.clone(),
                ));
            }
            AdmissionDecision::Quarantined { .. } => {
                return Err(PeerReconciliationError::PeerQuarantined(
                    submission.submitter_peer_id.clone(),
                ));
            }
        }

        // 2. Build ReconciliationInput and delegate to the engine.
        let input = ReconciliationInput {
            work_id: submission.work_id.clone(),
            baseline_commit_hash: submission.baseline_commit_hash.clone(),
            authority_grant_id: format!("peer-grant-{}", submission.submitter_peer_id),
            authority_grant_expires_secs: u64::MAX,
            artifact_hash: submission.artifact_hash.clone(),
            evidence_records: submission.evidence_records.clone(),
            active_intent_revision: accepted_state.active_intent_revision.clone(),
            claimed_intent_revision: submission.claimed_intent_revision.clone(),
            reserved_budget_usd: submission.actual_cost_usd + rust_decimal::Decimal::new(1, 0),
            actual_cost_usd: submission.actual_cost_usd,
            quality_score: submission.quality_score,
        };

        Ok(self.engine.reconcile(&input, accepted_state, now_secs)?)
    }
}
