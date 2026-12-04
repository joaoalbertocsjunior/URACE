use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use urace_qualification::evidence_admissibility::EvidenceRecord;

/// A result submission from a remote peer, carrying everything needed for
/// the two-node reconciliation path.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerResultSubmission {
    pub submitter_peer_id: String,
    pub work_id: String,
    pub baseline_commit_hash: String,
    pub artifact_hash: String,
    pub evidence_records: Vec<EvidenceRecord>,
    pub claimed_intent_revision: String,
    pub actual_cost_usd: Decimal,
    pub quality_score: f64,
    pub submitted_at_secs: u64,
}
