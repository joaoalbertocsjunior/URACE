//! Separation of duties enforcement for economic operations.
//!
//! A contributor must not verify their own claim (enforced here).
//! Wave 9 (ECO-SPEC-3) adds the `ContributionClaim` state machine so the
//! submit → verify → attribute flow is traceable and auditable.

use urace_types::EconomyScope;

#[derive(Debug, PartialEq, Eq)]
pub enum DutiesError {
    SelfVerification {
        contributor: String,
    },
    SelfAttribution {
        verifier: String,
    },
    UnauthorizedSettlement {
        initiator: String,
    },
    /// ECO-SPEC-3: a funder must not also be the authorizer for the same claim.
    FunderAuthorization {
        funder: String,
    },
}

pub fn check_contributor_not_verifier(
    contributor_id: &str,
    verifier_id: &str,
) -> Result<(), DutiesError> {
    if contributor_id == verifier_id {
        return Err(DutiesError::SelfVerification {
            contributor: contributor_id.to_owned(),
        });
    }
    Ok(())
}

pub fn check_verifier_not_attributing_own(
    verifier_id: &str,
    attribution_target: &str,
) -> Result<(), DutiesError> {
    if verifier_id == attribution_target {
        return Err(DutiesError::SelfAttribution {
            verifier: verifier_id.to_owned(),
        });
    }
    Ok(())
}

/// ECO-SPEC-3: a funder must not also be the authorizer for the same economic action.
pub fn check_funder_not_authorizer(
    funder_id: &str,
    authorizer_id: &str,
) -> Result<(), DutiesError> {
    if funder_id == authorizer_id {
        return Err(DutiesError::FunderAuthorization {
            funder: funder_id.to_owned(),
        });
    }
    Ok(())
}

// ── ContributionClaim (ECO-SPEC-3) ───────────────────────────────────────────

/// Lifecycle of a single contribution claim.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ClaimStatus {
    Submitted,
    UnderReview,
    Verified,
    Rejected,
    Attributed,
}

/// A contribution claim travels submit → verify → attribute.
/// Separation of duties is enforced at verify-time: the verifier cannot be the
/// original contributor.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ContributionClaim {
    pub claim_id: String,
    pub contributor_id: String,
    pub work_ref: String,
    pub artifact_digest: String,
    pub status: ClaimStatus,
    pub submitted_at_ms: u64,
    pub verifier_id: Option<String>,
    pub attributed_amount: Option<u64>,
    /// Dual-rail scope tag. Fixed at mint time (irreversible per asset ID).
    /// Backward compat: records without this field deserialize as `Required`.
    #[serde(default)]
    pub economy_scope: EconomyScope,
}

impl ContributionClaim {
    /// Create a new claim, optionally checking that the contributor is not already
    /// in the active verifier set (economic separation-of-duties, §CLAUDE.md).
    /// Pass `verifier_set = None` when no verifier pool is established yet.
    pub fn submit(
        contributor_id: &str,
        work_ref: &str,
        artifact_digest: &str,
        verifier_set: Option<&std::collections::HashSet<String>>,
    ) -> Result<Self, ContributionError> {
        if let Some(verifiers) = verifier_set {
            if verifiers.contains(contributor_id) {
                return Err(ContributionError::SelfVerification);
            }
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Ok(Self {
            claim_id: uuid::Uuid::now_v7().to_string(),
            contributor_id: contributor_id.to_owned(),
            work_ref: work_ref.to_owned(),
            artifact_digest: artifact_digest.to_owned(),
            status: ClaimStatus::Submitted,
            submitted_at_ms: now,
            verifier_id: None,
            attributed_amount: None,
            economy_scope: EconomyScope::default(),
        })
    }

    /// Fix the scope at mint time. Irreversible per asset ID — a scope upgrade
    /// requires a new claim/asset ID. Default is `EconomyScope::Required`.
    #[must_use]
    pub fn with_scope(mut self, scope: EconomyScope) -> Self {
        self.economy_scope = scope;
        self
    }

    /// Record the verifier, enforcing `verifier_id != contributor_id`.
    pub fn verify(&mut self, verifier_id: &str) -> Result<(), ContributionError> {
        if verifier_id == self.contributor_id {
            return Err(ContributionError::SelfVerification);
        }
        if matches!(self.status, ClaimStatus::Verified | ClaimStatus::Attributed) {
            return Err(ContributionError::AlreadyVerified);
        }
        self.verifier_id = Some(verifier_id.to_owned());
        self.status = ClaimStatus::Verified;
        Ok(())
    }

    /// Record the attributed amount — only valid once `status == Verified`.
    pub fn attribute(&mut self, amount_units: u64) -> Result<(), ContributionError> {
        if self.status != ClaimStatus::Verified {
            return Err(ContributionError::NotVerified);
        }
        self.attributed_amount = Some(amount_units);
        self.status = ClaimStatus::Attributed;
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
pub enum ContributionError {
    SelfVerification,
    NotVerified,
    AlreadyVerified,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contributor_is_verifier_returns_err() {
        let result = check_contributor_not_verifier("alice", "alice");
        assert_eq!(
            result,
            Err(DutiesError::SelfVerification {
                contributor: "alice".to_owned()
            })
        );
    }

    #[test]
    fn different_contributor_and_verifier_returns_ok() {
        assert!(check_contributor_not_verifier("alice", "bob").is_ok());
    }

    #[test]
    fn verifier_self_attribution_returns_err() {
        let result = check_verifier_not_attributing_own("carol", "carol");
        assert_eq!(
            result,
            Err(DutiesError::SelfAttribution {
                verifier: "carol".to_owned()
            })
        );
    }

    // ── ContributionClaim tests (ECO-SPEC-3) ─────────────────────────────────

    #[test]
    fn test_contributor_cannot_self_verify() {
        let mut claim = ContributionClaim::submit("alice", "work-1", "sha256:abc", None).unwrap();
        let err = claim.verify("alice");
        assert_eq!(err, Err(ContributionError::SelfVerification));
        // Status must remain Submitted on rejection.
        assert_eq!(claim.status, ClaimStatus::Submitted);
        assert!(claim.verifier_id.is_none());
    }

    #[test]
    fn test_verify_then_attribute() {
        let mut claim = ContributionClaim::submit("alice", "work-2", "sha256:def", None).unwrap();
        assert_eq!(claim.status, ClaimStatus::Submitted);

        claim.verify("bob").unwrap();
        assert_eq!(claim.status, ClaimStatus::Verified);
        assert_eq!(claim.verifier_id.as_deref(), Some("bob"));

        claim.attribute(500).unwrap();
        assert_eq!(claim.status, ClaimStatus::Attributed);
        assert_eq!(claim.attributed_amount, Some(500));
    }

    #[test]
    fn test_attribute_requires_verified() {
        let mut claim = ContributionClaim::submit("alice", "work-3", "sha256:ghi", None).unwrap();
        let err = claim.attribute(100);
        assert_eq!(err, Err(ContributionError::NotVerified));
        assert_eq!(claim.status, ClaimStatus::Submitted);
    }

    #[test]
    fn test_double_verify_rejected() {
        let mut claim = ContributionClaim::submit("alice", "work-4", "sha256:jkl", None).unwrap();
        claim.verify("bob").unwrap();
        let err = claim.verify("carol");
        assert_eq!(err, Err(ContributionError::AlreadyVerified));
    }

    #[test]
    fn test_claim_id_is_uuid_v7() {
        let claim = ContributionClaim::submit("alice", "work-5", "sha256:mno", None).unwrap();
        // UUID v7 strings are 36 chars with the version nibble '7' at index 14.
        assert_eq!(claim.claim_id.len(), 36);
        assert_eq!(claim.claim_id.chars().nth(14), Some('7'));
    }

    #[test]
    fn contributor_in_verifier_set_is_rejected() {
        let mut set = std::collections::HashSet::new();
        set.insert("alice".to_string());
        let err = ContributionClaim::submit("alice", "work-6", "sha256:pqr", Some(&set));
        assert!(matches!(err, Err(ContributionError::SelfVerification)));
    }

    #[test]
    fn contributor_not_in_verifier_set_is_accepted() {
        let mut set = std::collections::HashSet::new();
        set.insert("bob".to_string());
        let claim = ContributionClaim::submit("alice", "work-7", "sha256:stu", Some(&set));
        assert!(claim.is_ok());
    }

    // ── check_funder_not_authorizer (ECO-SPEC-3) ─────────────────────────────

    #[test]
    fn funder_is_authorizer_returns_err() {
        let result = check_funder_not_authorizer("treasury", "treasury");
        assert_eq!(
            result,
            Err(DutiesError::FunderAuthorization {
                funder: "treasury".to_owned()
            })
        );
    }

    #[test]
    fn different_funder_and_authorizer_returns_ok() {
        assert!(check_funder_not_authorizer("treasury", "governance").is_ok());
    }

    // ── EconomyScope on ContributionClaim (A1) ───────────────────────────────

    #[test]
    fn claim_default_scope_is_required() {
        let claim = ContributionClaim::submit("alice", "w", "sha256:x", None).unwrap();
        assert_eq!(claim.economy_scope, EconomyScope::Required);
    }

    #[test]
    fn claim_with_scope_meta_only() {
        let claim = ContributionClaim::submit("alice", "w", "sha256:x", None)
            .unwrap()
            .with_scope(EconomyScope::MetaOnly);
        assert_eq!(claim.economy_scope, EconomyScope::MetaOnly);
    }

    #[test]
    fn claim_serde_backward_compat_without_scope() {
        // Legacy wire shape with no `economy_scope` field must deserialize to Required.
        let legacy = r#"{
            "claim_id":"00000000-0000-7000-8000-000000000000",
            "contributor_id":"alice",
            "work_ref":"w",
            "artifact_digest":"sha256:x",
            "status":"Submitted",
            "submitted_at_ms":0,
            "verifier_id":null,
            "attributed_amount":null
        }"#;
        let claim: ContributionClaim = serde_json::from_str(legacy).unwrap();
        assert_eq!(claim.economy_scope, EconomyScope::Required);
    }
}
