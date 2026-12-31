use serde::{Deserialize, Serialize};

/// Policy governing hands-free acceptance of P2P-sourced features.
///
/// All thresholds must pass simultaneously; a single miss forces manual review.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoApprovalPolicy {
    /// Master switch. Default: true (enabled with safe thresholds).
    pub enabled: bool,
    /// Minimum evidence grade (0=unverified..3=formally verified). Default: 2.
    pub min_evidence_grade: u8,
    /// Minimum distinct peer attestations required. Default: 3 (stricter than mint quorum of 2).
    pub min_peer_attestations: u8,
    /// Minimum score_delta for auto-approval. Default: 0.15.
    pub min_score_delta: f64,
    /// Maximum UCR spend per epoch via auto-approval. 0 = unlimited. Default: 10_000_000_000 (100 UCR).
    pub epoch_budget_cap_ucr: u64,
    /// PR-A: when true, auto-approval is denied if no settled payment proof is present.
    /// Default: true.
    #[serde(default = "default_require_proof")]
    pub require_proof: bool,
}

fn default_require_proof() -> bool {
    true
}

impl Default for AutoApprovalPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            min_evidence_grade: 2,
            min_peer_attestations: 3,
            min_score_delta: 0.15,
            epoch_budget_cap_ucr: 10_000_000_000,
            require_proof: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AutoApprovalDecision {
    Approved { reason: String },
    RequiresManualReview { reason: String },
}

pub struct AutoApprover;

impl AutoApprover {
    /// Evaluate whether a qualification result can be auto-approved.
    ///
    /// `score_delta`, `evidence_grade`, and `peer_attestations` come from the
    /// qualification result. `epoch_spend_so_far` is how much UCR has already
    /// been auto-approved this epoch.
    ///
    /// Pass `feature_deprecated = true` when the target feature is force-deprecated;
    /// a deprecated feature is auto-denied regardless of all other policy settings.
    pub fn evaluate(
        policy: &AutoApprovalPolicy,
        score_delta: f64,
        evidence_grade: u8,
        peer_attestations: u8,
        entitlement_amount_ucr: u64,
        epoch_spend_so_far: u64,
    ) -> AutoApprovalDecision {
        Self::evaluate_with_deprecation_check(
            policy,
            score_delta,
            evidence_grade,
            peer_attestations,
            entitlement_amount_ucr,
            epoch_spend_so_far,
            false,
        )
    }

    /// Variant of `evaluate` that also accepts a deprecation flag.
    ///
    /// When `feature_deprecated` is true the borrow is auto-denied unconditionally.
    pub fn evaluate_with_deprecation_check(
        policy: &AutoApprovalPolicy,
        score_delta: f64,
        evidence_grade: u8,
        peer_attestations: u8,
        entitlement_amount_ucr: u64,
        epoch_spend_so_far: u64,
        feature_deprecated: bool,
    ) -> AutoApprovalDecision {
        Self::evaluate_full(
            policy,
            score_delta,
            evidence_grade,
            peer_attestations,
            entitlement_amount_ucr,
            epoch_spend_so_far,
            feature_deprecated,
            true, // proof_present defaults to true for backward compat
        )
    }

    /// Full evaluation including PR-A proof-present check.
    ///
    /// When `policy.require_proof` is true and `proof_present` is false, the borrow
    /// is auto-denied unconditionally, regardless of score, grade, or attestations.
    // Public evaluation API: 8 independent inputs by design; bundling into a struct
    // would obscure the per-field threshold semantics documented above.
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_full(
        policy: &AutoApprovalPolicy,
        score_delta: f64,
        evidence_grade: u8,
        peer_attestations: u8,
        entitlement_amount_ucr: u64,
        epoch_spend_so_far: u64,
        feature_deprecated: bool,
        proof_present: bool,
    ) -> AutoApprovalDecision {
        if feature_deprecated {
            return AutoApprovalDecision::RequiresManualReview {
                reason: "feature is force-deprecated; borrowing is not permitted".into(),
            };
        }

        if policy.require_proof && !proof_present {
            return AutoApprovalDecision::RequiresManualReview {
                reason: "no settled payment proof present; borrow requires payment proof".into(),
            };
        }

        if !policy.enabled {
            return AutoApprovalDecision::RequiresManualReview {
                reason: "auto-approval disabled".into(),
            };
        }

        if score_delta < policy.min_score_delta {
            return AutoApprovalDecision::RequiresManualReview {
                reason: format!(
                    "score_delta {score_delta:.4} below threshold {:.4}",
                    policy.min_score_delta
                ),
            };
        }

        if evidence_grade < policy.min_evidence_grade {
            return AutoApprovalDecision::RequiresManualReview {
                reason: format!(
                    "evidence_grade {evidence_grade} below minimum {}",
                    policy.min_evidence_grade
                ),
            };
        }

        if peer_attestations < policy.min_peer_attestations {
            return AutoApprovalDecision::RequiresManualReview {
                reason: format!(
                    "peer_attestations {peer_attestations} below minimum {}",
                    policy.min_peer_attestations
                ),
            };
        }

        // Budget cap: 0 means unlimited.
        if policy.epoch_budget_cap_ucr > 0 {
            let projected = epoch_spend_so_far.saturating_add(entitlement_amount_ucr);
            if projected > policy.epoch_budget_cap_ucr {
                return AutoApprovalDecision::RequiresManualReview {
                    reason: format!(
                        "projected epoch spend {projected} would exceed cap {}",
                        policy.epoch_budget_cap_ucr
                    ),
                };
            }
        }

        AutoApprovalDecision::Approved {
            reason: "all thresholds met".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_policy() -> AutoApprovalPolicy {
        AutoApprovalPolicy::default()
    }

    #[test]
    fn test_auto_approved_when_all_thresholds_met() {
        let policy = default_policy();
        let decision = AutoApprover::evaluate(&policy, 0.20, 2, 3, 1_000_000, 0);
        assert!(
            matches!(decision, AutoApprovalDecision::Approved { .. }),
            "expected Approved, got {decision:?}"
        );
    }

    #[test]
    fn test_requires_review_when_disabled() {
        let policy = AutoApprovalPolicy {
            enabled: false,
            ..default_policy()
        };
        let decision = AutoApprover::evaluate(&policy, 0.20, 2, 3, 1_000_000, 0);
        assert!(
            matches!(decision, AutoApprovalDecision::RequiresManualReview { ref reason } if reason.contains("disabled")),
            "expected RequiresManualReview(disabled), got {decision:?}"
        );
    }

    #[test]
    fn test_requires_review_when_score_delta_too_low() {
        let policy = default_policy();
        let decision = AutoApprover::evaluate(&policy, 0.10, 2, 3, 1_000_000, 0);
        assert!(
            matches!(decision, AutoApprovalDecision::RequiresManualReview { ref reason } if reason.contains("score_delta")),
            "expected RequiresManualReview(score_delta), got {decision:?}"
        );
    }

    #[test]
    fn test_requires_review_when_evidence_grade_too_low() {
        let policy = default_policy();
        let decision = AutoApprover::evaluate(&policy, 0.20, 1, 3, 1_000_000, 0);
        assert!(
            matches!(decision, AutoApprovalDecision::RequiresManualReview { ref reason } if reason.contains("evidence_grade")),
            "expected RequiresManualReview(evidence_grade), got {decision:?}"
        );
    }

    #[test]
    fn test_requires_review_when_attestations_too_few() {
        let policy = default_policy();
        let decision = AutoApprover::evaluate(&policy, 0.20, 2, 2, 1_000_000, 0);
        assert!(
            matches!(decision, AutoApprovalDecision::RequiresManualReview { ref reason } if reason.contains("peer_attestations")),
            "expected RequiresManualReview(peer_attestations), got {decision:?}"
        );
    }

    #[test]
    fn test_requires_review_when_budget_exceeded() {
        let policy = default_policy(); // cap = 10_000_000_000
                                       // epoch already spent 9_500_000_000, new entitlement would push over cap
        let decision = AutoApprover::evaluate(&policy, 0.20, 2, 3, 600_000_000, 9_500_000_000);
        assert!(
            matches!(decision, AutoApprovalDecision::RequiresManualReview { ref reason } if reason.contains("epoch spend")),
            "expected RequiresManualReview(budget), got {decision:?}"
        );
    }

    #[test]
    fn test_unlimited_budget_cap_never_blocks() {
        let policy = AutoApprovalPolicy {
            epoch_budget_cap_ucr: 0, // unlimited
            ..default_policy()
        };
        let decision = AutoApprover::evaluate(
            &policy,
            0.20,
            2,
            3,
            u64::MAX, // enormous entitlement
            u64::MAX / 2,
        );
        assert!(
            matches!(decision, AutoApprovalDecision::Approved { .. }),
            "cap=0 should never block, got {decision:?}"
        );
    }

    #[test]
    fn test_deprecated_feature_always_denied() {
        let policy = default_policy();
        let decision = AutoApprover::evaluate_with_deprecation_check(
            &policy, 0.99, // excellent score
            3,    // highest evidence grade
            10,   // many attestations
            1,    // tiny entitlement
            0,    // no prior spend
            true, // feature is deprecated
        );
        assert!(
            matches!(decision, AutoApprovalDecision::RequiresManualReview { ref reason } if reason.contains("force-deprecated")),
            "deprecated feature must be denied regardless of policy, got {decision:?}"
        );
    }

    // ── PR-A require_proof tests ──────────────────────────────────────────────

    #[test]
    fn require_proof_true_no_proof_denied() {
        let policy = AutoApprovalPolicy {
            require_proof: true,
            ..default_policy()
        };
        let decision = AutoApprover::evaluate_full(&policy, 0.99, 3, 10, 1, 0, false, false);
        assert!(
            matches!(decision, AutoApprovalDecision::RequiresManualReview { ref reason } if reason.contains("payment proof")),
            "missing proof must be denied, got {decision:?}"
        );
    }

    #[test]
    fn require_proof_true_with_proof_approved() {
        let policy = AutoApprovalPolicy {
            require_proof: true,
            ..default_policy()
        };
        let decision = AutoApprover::evaluate_full(&policy, 0.99, 3, 10, 1, 0, false, true);
        assert!(
            matches!(decision, AutoApprovalDecision::Approved { .. }),
            "proof present must pass, got {decision:?}"
        );
    }

    #[test]
    fn require_proof_false_no_proof_allowed() {
        let policy = AutoApprovalPolicy {
            require_proof: false,
            ..default_policy()
        };
        let decision = AutoApprover::evaluate_full(&policy, 0.99, 3, 10, 1, 0, false, false);
        assert!(
            matches!(decision, AutoApprovalDecision::Approved { .. }),
            "require_proof=false must not block, got {decision:?}"
        );
    }
}
