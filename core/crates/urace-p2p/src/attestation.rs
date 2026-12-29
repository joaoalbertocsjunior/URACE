//! Multi-peer attestation wire types and quorum collector.
//!
//! Implements the protocol specified in Sprint 31 Design 1 + 2.
//!
//! When `QuorumConfig::min_peers == 1` (the default), the collector degenerates
//! to single-node behaviour: one Accept response satisfies quorum. Existing
//! callers that drive `attempt_single_node_acceptance` are unaffected until
//! the transport layer is wired in Sprint 34.

use serde::{Deserialize, Serialize};

// ── Wire types ────────────────────────────────────────────────────────────────

/// Sent by the proposer to each validator peer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttestRequest {
    /// UUID v7 of the pending candidate.
    pub candidate_id: String,
    /// SHA-256 hex of the serialised `EvidenceRecord` vec (canonical JSON).
    pub evidence_hash: String,
    pub proposer_peer_id: String,
    /// Unix timestamp after which validators should not respond.
    pub deadline_secs: u64,
}

/// Sent by each validator back to the proposer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttestResponse {
    pub candidate_id: String,
    pub peer_id: String,
    pub verdict: AttestVerdict,
    /// UUID of the evidence record the validator checked.
    pub evidence_id: String,
    /// ed25519 signature over `"{candidate_id}|{verdict}|{evidence_id}"`.
    pub signature_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttestVerdict {
    Accept,
    Reject,
    Abstain,
}

impl std::fmt::Display for AttestVerdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AttestVerdict::Accept => write!(f, "accept"),
            AttestVerdict::Reject => write!(f, "reject"),
            AttestVerdict::Abstain => write!(f, "abstain"),
        }
    }
}

/// Sent by a validator that holds contradicting evidence to the proposer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContradictRequest {
    pub candidate_id: String,
    /// Serialised `EvidenceRecord` JSON — must be non-ExecutorClaim.
    pub contradicting_evidence: serde_json::Value,
    pub reason: String,
    pub validator_peer_id: String,
    /// ed25519 signature over `"{candidate_id}|{evidence_id}|{reason}"`.
    pub signature_hex: String,
}

/// Proposer's reply to a `ContradictRequest`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContradictAck {
    pub candidate_id: String,
    /// True when the proposer accepted the contradiction and rejected the candidate.
    pub accepted: bool,
    pub reason: String,
}

// ── Errors ────────────────────────────────────────────────────────────────────

#[derive(Debug)]
pub enum AttestError {
    /// Response is for a different candidate.
    CandidateMismatch { got: String, want: String },
    /// Duplicate response from the same peer.
    DuplicatePeer(String),
    /// Collector deadline has already passed.
    Expired,
}

impl std::fmt::Display for AttestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AttestError::CandidateMismatch { got, want } => {
                write!(f, "candidate mismatch: got {got}, want {want}")
            }
            AttestError::DuplicatePeer(p) => write!(f, "duplicate response from peer {p}"),
            AttestError::Expired => write!(f, "attestation deadline expired"),
        }
    }
}

// ── QuorumConfig ──────────────────────────────────────────────────────────────

/// Parameters controlling quorum evaluation.
#[derive(Debug, Clone)]
pub struct QuorumConfig {
    /// Minimum number of `Accept` responses required. Default: 1 (single-node mode).
    pub min_peers: u32,
    /// Fraction of responding peers that must `Accept` (0.0–1.0). Default: 0.67.
    pub quorum_fraction: f64,
    /// Seconds from construction until the collector is expired.
    pub timeout_secs: u64,
}

impl Default for QuorumConfig {
    fn default() -> Self {
        QuorumConfig {
            min_peers: 1,
            quorum_fraction: 0.67,
            timeout_secs: 30,
        }
    }
}

// ── QuorumVerdict ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuorumVerdict {
    /// Quorum of Accepts received — candidate may advance.
    Accept,
    /// At least one Reject received such that quorum is impossible.
    Reject,
    /// Deadline passed without achieving quorum.
    NoQuorum,
    /// Still collecting — verdict not yet determined.
    Pending,
}

// ── IndependentValidatorThreshold ────────────────────────────────────────────

/// Pre-configured quorum for `IndependentValidator`-tier consensus: ≥ 2 of N peers accept,
/// with a 0.67 fraction requirement (2-of-3 is the canonical case).
///
/// Wraps `QuorumAttestationCollector` with the standard threshold so callers
/// don't have to repeat the magic numbers.
pub struct IndependentValidatorThreshold {
    collector: QuorumAttestationCollector,
}

impl IndependentValidatorThreshold {
    pub fn new(candidate_id: impl Into<String>) -> Self {
        IndependentValidatorThreshold {
            collector: QuorumAttestationCollector::new(
                candidate_id,
                QuorumConfig {
                    min_peers: 2,
                    // Exact 2/3 so that 2 accepts out of 3 responses meets the threshold.
                    quorum_fraction: 2.0 / 3.0,
                    timeout_secs: 30,
                },
            ),
        }
    }

    pub fn collect(&mut self, response: AttestResponse) -> Result<(), AttestError> {
        self.collector.collect(response)
    }

    pub fn verdict(&self) -> QuorumVerdict {
        self.collector.verdict()
    }

    pub fn is_expired(&self) -> bool {
        self.collector.is_expired()
    }
}

// ── QuorumAttestationCollector ────────────────────────────────────────────────

/// Collects `AttestResponse` messages and evaluates quorum.
pub struct QuorumAttestationCollector {
    candidate_id: String,
    config: QuorumConfig,
    responses: Vec<AttestResponse>,
    seen_peers: std::collections::HashSet<String>,
    deadline: std::time::Instant,
}

impl QuorumAttestationCollector {
    pub fn new(candidate_id: impl Into<String>, config: QuorumConfig) -> Self {
        let timeout = std::time::Duration::from_secs(config.timeout_secs);
        QuorumAttestationCollector {
            candidate_id: candidate_id.into(),
            deadline: std::time::Instant::now() + timeout,
            config,
            responses: Vec::new(),
            seen_peers: std::collections::HashSet::new(),
        }
    }

    /// Add a response. Returns `Err` on mismatch, duplicate, or expiry.
    pub fn collect(&mut self, response: AttestResponse) -> Result<(), AttestError> {
        if self.is_expired() {
            return Err(AttestError::Expired);
        }
        if response.candidate_id != self.candidate_id {
            return Err(AttestError::CandidateMismatch {
                got: response.candidate_id.clone(),
                want: self.candidate_id.clone(),
            });
        }
        if !self.seen_peers.insert(response.peer_id.clone()) {
            return Err(AttestError::DuplicatePeer(response.peer_id.clone()));
        }
        self.responses.push(response);
        Ok(())
    }

    /// Current verdict based on collected responses.
    pub fn verdict(&self) -> QuorumVerdict {
        let accepts = self
            .responses
            .iter()
            .filter(|r| r.verdict == AttestVerdict::Accept)
            .count() as u32;
        let rejects = self
            .responses
            .iter()
            .filter(|r| r.verdict == AttestVerdict::Reject)
            .count() as u32;
        let responding = self.responses.len() as u32;

        // Early rejection: if remaining possible accepts can't reach quorum.
        // Abstain responses count as responding but not as accept.
        // We only need to check if quorum is still achievable when rejections arrive.
        if rejects > 0 {
            // Max possible accepts if all future responses are Accept.
            // For now: immediate reject on any Reject response (conservative).
            return QuorumVerdict::Reject;
        }

        if accepts >= self.config.min_peers {
            let fraction = if responding == 0 {
                0.0
            } else {
                accepts as f64 / responding as f64
            };
            if fraction >= self.config.quorum_fraction {
                return QuorumVerdict::Accept;
            }
        }

        if self.is_expired() {
            return QuorumVerdict::NoQuorum;
        }

        QuorumVerdict::Pending
    }

    pub fn is_expired(&self) -> bool {
        std::time::Instant::now() >= self.deadline
    }

    pub fn responses(&self) -> &[AttestResponse] {
        &self.responses
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn accept_response(candidate_id: &str, peer_id: &str) -> AttestResponse {
        AttestResponse {
            candidate_id: candidate_id.to_string(),
            peer_id: peer_id.to_string(),
            verdict: AttestVerdict::Accept,
            evidence_id: "ev-1".to_string(),
            signature_hex: "00".repeat(32),
        }
    }

    fn reject_response(candidate_id: &str, peer_id: &str) -> AttestResponse {
        AttestResponse {
            candidate_id: candidate_id.to_string(),
            peer_id: peer_id.to_string(),
            verdict: AttestVerdict::Reject,
            evidence_id: "ev-1".to_string(),
            signature_hex: "00".repeat(32),
        }
    }

    #[test]
    fn single_peer_mode_accepts_on_one_response() {
        let mut col = QuorumAttestationCollector::new(
            "cid-1",
            QuorumConfig {
                min_peers: 1,
                quorum_fraction: 1.0,
                timeout_secs: 30,
            },
        );
        col.collect(accept_response("cid-1", "peer-a")).unwrap();
        assert_eq!(col.verdict(), QuorumVerdict::Accept);
    }

    #[test]
    fn two_peer_quorum_requires_both() {
        let mut col = QuorumAttestationCollector::new(
            "cid-2",
            QuorumConfig {
                min_peers: 2,
                quorum_fraction: 0.67,
                timeout_secs: 30,
            },
        );
        col.collect(accept_response("cid-2", "peer-a")).unwrap();
        assert_eq!(
            col.verdict(),
            QuorumVerdict::Pending,
            "one accept is not enough for min_peers=2"
        );
        col.collect(accept_response("cid-2", "peer-b")).unwrap();
        assert_eq!(col.verdict(), QuorumVerdict::Accept);
    }

    #[test]
    fn reject_causes_immediate_reject_verdict() {
        let mut col = QuorumAttestationCollector::new("cid-3", QuorumConfig::default());
        col.collect(reject_response("cid-3", "peer-a")).unwrap();
        assert_eq!(col.verdict(), QuorumVerdict::Reject);
    }

    #[test]
    fn duplicate_peer_rejected() {
        let mut col = QuorumAttestationCollector::new("cid-4", QuorumConfig::default());
        col.collect(accept_response("cid-4", "peer-a")).unwrap();
        let err = col
            .collect(accept_response("cid-4", "peer-a"))
            .expect_err("duplicate peer must be rejected");
        assert!(matches!(err, AttestError::DuplicatePeer(_)));
    }

    #[test]
    fn candidate_mismatch_rejected() {
        let mut col = QuorumAttestationCollector::new("cid-5", QuorumConfig::default());
        let err = col
            .collect(accept_response("wrong-cid", "peer-a"))
            .expect_err("mismatched candidate must be rejected");
        assert!(matches!(err, AttestError::CandidateMismatch { .. }));
    }

    #[test]
    fn expired_collector_rejects_new_responses() {
        let mut col = QuorumAttestationCollector::new(
            "cid-6",
            QuorumConfig {
                min_peers: 1,
                quorum_fraction: 1.0,
                timeout_secs: 0,
            },
        );
        // Sleep 1ms to ensure deadline has passed.
        std::thread::sleep(std::time::Duration::from_millis(1));
        let err = col
            .collect(accept_response("cid-6", "peer-a"))
            .expect_err("expired collector must reject new responses");
        assert!(matches!(err, AttestError::Expired));
    }

    #[test]
    fn no_quorum_when_expired_with_insufficient_accepts() {
        let col = QuorumAttestationCollector::new(
            "cid-7",
            QuorumConfig {
                min_peers: 2,
                quorum_fraction: 0.67,
                timeout_secs: 0,
            },
        );
        // Force deadline past — verdict should be NoQuorum with no responses.
        std::thread::sleep(std::time::Duration::from_millis(1));
        assert_eq!(col.verdict(), QuorumVerdict::NoQuorum);
    }

    #[test]
    fn independent_validator_threshold_two_of_three_accepts() {
        // Three validators: peer-a and peer-b Accept, peer-c Abstains.
        // With min_peers=2 and quorum_fraction=0.67 (2/3 ≈ 0.67), this is quorum.
        let mut ivt = IndependentValidatorThreshold::new("cid-ivt");
        let abstain = AttestResponse {
            candidate_id: "cid-ivt".into(),
            peer_id: "peer-c".into(),
            verdict: AttestVerdict::Abstain,
            evidence_id: "ev-1".into(),
            signature_hex: "00".repeat(32),
        };
        ivt.collect(accept_response("cid-ivt", "peer-a")).unwrap();
        assert_eq!(
            ivt.verdict(),
            QuorumVerdict::Pending,
            "one accept is not quorum"
        );
        ivt.collect(accept_response("cid-ivt", "peer-b")).unwrap();
        assert_eq!(
            ivt.verdict(),
            QuorumVerdict::Accept,
            "two accepts of three is quorum"
        );
        ivt.collect(abstain).unwrap();
        assert_eq!(
            ivt.verdict(),
            QuorumVerdict::Accept,
            "quorum holds after abstain"
        );
    }

    #[test]
    fn independent_validator_threshold_single_accept_not_enough() {
        let mut ivt = IndependentValidatorThreshold::new("cid-ivt2");
        ivt.collect(accept_response("cid-ivt2", "peer-a")).unwrap();
        assert_eq!(ivt.verdict(), QuorumVerdict::Pending);
    }

    #[test]
    fn attest_request_serialises() {
        let req = AttestRequest {
            candidate_id: "cid".into(),
            evidence_hash: "abc".into(),
            proposer_peer_id: "proposer".into(),
            deadline_secs: 9999,
        };
        let json = serde_json::to_string(&req).unwrap();
        let restored: AttestRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.candidate_id, "cid");
    }

    #[test]
    fn contradict_request_serialises() {
        let req = ContradictRequest {
            candidate_id: "cid".into(),
            contradicting_evidence: serde_json::json!({"source_type": "deterministic_test"}),
            reason: "hash mismatch".into(),
            validator_peer_id: "validator".into(),
            signature_hex: "00".repeat(32),
        };
        let json = serde_json::to_string(&req).unwrap();
        let restored: ContradictRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.reason, "hash mismatch");
    }
}
