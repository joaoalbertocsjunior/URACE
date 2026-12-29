//! B3 — Federated cross-verification with M-of-N peer evidence uplift.
//!
//! When M-of-N peers approve a claim's evidence, the evidence grade is uplifted
//! to E3 (highest grade), enabling higher acceptance rewards.
//!
//! # Invariants
//! - **Economic separation of duties**: the contributor peer_id must not appear in the
//!   verifier set. Callers must enforce `check_contributor_not_verifier` before submitting.
//! - **Authority gate**: the authorization decision is checked once; verifiers never
//!   re-request authority — TOCTOU prevention.
//! - **M-of-N quorum**: uplift fires only when `approvals >= threshold`. Partial approval
//!   is not an uplift — it returns the original grade unchanged.

use urace_authority::AuthorizationDecision;
use urace_economics::EvidenceGrade;

// ── PeerVerifier trait ────────────────────────────────────────────────────────

/// Result from a single peer verification request.
#[derive(Debug, Clone)]
pub struct PeerVerificationResult {
    pub peer_id: String,
    pub approved: bool,
    pub reason: String,
}

/// Thin trait over peer-to-peer evidence verification.
/// Each implementation sends the claim evidence to one remote peer and collects its verdict.
pub trait PeerVerifier: Send + Sync {
    fn verify_evidence(
        &self,
        claim_id: &str,
        evidence_summary: &str,
        decision: &AuthorizationDecision,
    ) -> PeerVerificationResult;

    fn peer_id(&self) -> &str;
}

// ── CrossVerifier ─────────────────────────────────────────────────────────────

/// Report returned by `CrossVerifier::verify`.
#[derive(Debug, Clone)]
pub struct CrossVerificationReport {
    pub approvals: u32,
    pub rejections: u32,
    /// M value — minimum approvals required for uplift.
    pub threshold: u32,
    pub passed: bool,
    /// Evidence grade after cross-verification. E2→E3 on M-of-N approval.
    pub uplifted_grade: EvidenceGrade,
}

/// M-of-N federated cross-verifier.
///
/// Sends evidence to all configured peer verifiers and uplifts the evidence grade
/// to E3 when at least `threshold` peers approve.
pub struct CrossVerifier {
    peers: Vec<Box<dyn PeerVerifier>>,
    threshold: u32,
}

impl CrossVerifier {
    /// Create a new `CrossVerifier` requiring `threshold` approvals out of `peers.len()`.
    pub fn new(peers: Vec<Box<dyn PeerVerifier>>, threshold: u32) -> Self {
        Self { peers, threshold }
    }

    /// Run cross-verification for `claim_id` with the given `evidence_summary`.
    ///
    /// The `decision` is resolved once by the caller and passed unchanged to all peers.
    /// Returns a `CrossVerificationReport` with the resulting evidence grade.
    pub fn verify(
        &self,
        claim_id: &str,
        evidence_summary: &str,
        current_grade: EvidenceGrade,
        decision: &AuthorizationDecision,
    ) -> CrossVerificationReport {
        if let AuthorizationDecision::Deny(reason) = decision {
            return CrossVerificationReport {
                approvals: 0,
                rejections: 0,
                threshold: self.threshold,
                passed: false,
                uplifted_grade: current_grade,
            };
        }

        let mut approvals = 0u32;
        let mut rejections = 0u32;

        for peer in &self.peers {
            let result = peer.verify_evidence(claim_id, evidence_summary, decision);
            if result.approved {
                approvals += 1;
            } else {
                rejections += 1;
            }
        }

        let passed = approvals >= self.threshold;
        let uplifted_grade = if passed {
            uplift_to_e3(current_grade)
        } else {
            current_grade
        };

        CrossVerificationReport {
            approvals,
            rejections,
            threshold: self.threshold,
            passed,
            uplifted_grade,
        }
    }

    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }
}

/// Uplift an evidence grade to E3 on M-of-N approval.
/// Only uplifts E2 → E3; lower grades remain unchanged (they need separate uplift paths).
fn uplift_to_e3(grade: EvidenceGrade) -> EvidenceGrade {
    match grade {
        EvidenceGrade::E2 | EvidenceGrade::E3 => EvidenceGrade::E3,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_authority::AuthorizationDecision;
    use urace_economics::EvidenceGrade;

    struct AlwaysApprove {
        id: String,
    }
    impl PeerVerifier for AlwaysApprove {
        fn peer_id(&self) -> &str {
            &self.id
        }
        fn verify_evidence(
            &self,
            _c: &str,
            _e: &str,
            _d: &AuthorizationDecision,
        ) -> PeerVerificationResult {
            PeerVerificationResult {
                peer_id: self.id.clone(),
                approved: true,
                reason: "ok".into(),
            }
        }
    }

    struct AlwaysDeny {
        id: String,
    }
    impl PeerVerifier for AlwaysDeny {
        fn peer_id(&self) -> &str {
            &self.id
        }
        fn verify_evidence(
            &self,
            _c: &str,
            _e: &str,
            _d: &AuthorizationDecision,
        ) -> PeerVerificationResult {
            PeerVerificationResult {
                peer_id: self.id.clone(),
                approved: false,
                reason: "denied".into(),
            }
        }
    }

    fn decision() -> AuthorizationDecision {
        AuthorizationDecision::Allow
    }

    #[test]
    fn m_of_n_quorum_uplifts_e2_to_e3() {
        let peers: Vec<Box<dyn PeerVerifier>> = vec![
            Box::new(AlwaysApprove {
                id: "peer-1".into(),
            }),
            Box::new(AlwaysApprove {
                id: "peer-2".into(),
            }),
            Box::new(AlwaysDeny {
                id: "peer-3".into(),
            }),
        ];
        // threshold = 2: 2 approvals out of 3 → uplift
        let cv = CrossVerifier::new(peers, 2);
        let report = cv.verify("claim-001", "evidence text", EvidenceGrade::E2, &decision());
        assert!(report.passed);
        assert_eq!(report.approvals, 2);
        assert_eq!(report.rejections, 1);
        assert_eq!(report.uplifted_grade, EvidenceGrade::E3);
    }

    #[test]
    fn below_threshold_no_uplift() {
        let peers: Vec<Box<dyn PeerVerifier>> = vec![
            Box::new(AlwaysApprove {
                id: "peer-1".into(),
            }),
            Box::new(AlwaysDeny {
                id: "peer-2".into(),
            }),
            Box::new(AlwaysDeny {
                id: "peer-3".into(),
            }),
        ];
        // threshold = 2: only 1 approval → no uplift
        let cv = CrossVerifier::new(peers, 2);
        let report = cv.verify("claim-001", "evidence text", EvidenceGrade::E2, &decision());
        assert!(!report.passed);
        assert_eq!(report.uplifted_grade, EvidenceGrade::E2);
    }

    #[test]
    fn denied_decision_skips_verification() {
        let peers: Vec<Box<dyn PeerVerifier>> = vec![Box::new(AlwaysApprove {
            id: "peer-1".into(),
        })];
        let cv = CrossVerifier::new(peers, 1);
        let report = cv.verify(
            "claim-002",
            "evidence",
            EvidenceGrade::E2,
            &AuthorizationDecision::Deny("not permitted".into()),
        );
        assert!(!report.passed);
        assert_eq!(report.approvals, 0);
        assert_eq!(report.uplifted_grade, EvidenceGrade::E2);
    }

    #[test]
    fn e1_grade_not_uplifted_to_e3_on_approval() {
        let peers: Vec<Box<dyn PeerVerifier>> = vec![Box::new(AlwaysApprove {
            id: "peer-1".into(),
        })];
        // E1 cannot jump to E3 — only E2→E3 is allowed by cross-verification
        let cv = CrossVerifier::new(peers, 1);
        let report = cv.verify("claim-003", "evidence", EvidenceGrade::E1, &decision());
        assert!(report.passed);
        assert_eq!(
            report.uplifted_grade,
            EvidenceGrade::E1,
            "E1 must not uplift to E3 via cross-verification"
        );
    }

    #[test]
    fn e3_grade_stays_e3() {
        let peers: Vec<Box<dyn PeerVerifier>> = vec![Box::new(AlwaysApprove {
            id: "peer-1".into(),
        })];
        let cv = CrossVerifier::new(peers, 1);
        let report = cv.verify("claim-004", "evidence", EvidenceGrade::E3, &decision());
        assert_eq!(report.uplifted_grade, EvidenceGrade::E3);
    }
}
