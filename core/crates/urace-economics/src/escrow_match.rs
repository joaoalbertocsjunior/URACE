//! G8 — Escrow deliverable-scope match enforcement.
//!
//! Attack: buyer funds escrow for a `Required`-scope deliverable (paying
//! real UCR) and the seller ships a `MetaOnly`-scope artifact that merely
//! covers the same capability. Without this gate, escrow would release,
//! letting the buyer pay Required-rail prices for a free-rail asset — or
//! letting a seller launder a free-rail output into a paid-rail bounty.
//!
//! G8 forbids any cross-rail release. If `delivered_scope != required_scope`
//! the escrow routes to refund. The expected `capability_hash` must also
//! match the delivered artifact so a seller can't swap an unrelated
//! feature of the right scope for credit.
//!
//! Pure policy: caller persists escrow + refund ledgers; this module only
//! classifies.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_types::EconomyScope;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EscrowContext {
    pub escrow_id: String,
    pub buyer_id: String,
    pub seller_id: String,
    pub required_scope: EconomyScope,
    pub required_capability_hash: String,
    pub funded_units: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveredArtifact {
    pub artifact_id: String,
    pub delivered_scope: EconomyScope,
    pub delivered_capability_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchResult {
    /// Scope and capability match — escrow releases `release_units`.
    Release { release_units: u64 },
    /// Mismatch → funds route to refund, not seller.
    RefundRequired { reason: MismatchReason },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MismatchReason {
    ScopeMismatch {
        required: EconomyScope,
        delivered: EconomyScope,
    },
    CapabilityMismatch {
        required: String,
        delivered: String,
    },
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum EscrowMatchError {
    #[error("empty escrow, buyer, seller, or artifact identifier")]
    EmptyIdentifier,
    #[error("required_capability_hash must be non-empty")]
    EmptyCapabilityHash,
}

/// Decide whether to release the escrow or send it to refund.
pub fn check_scope_match(
    escrow: &EscrowContext,
    artifact: &DeliveredArtifact,
) -> Result<MatchResult, EscrowMatchError> {
    if escrow.escrow_id.is_empty()
        || escrow.buyer_id.is_empty()
        || escrow.seller_id.is_empty()
        || artifact.artifact_id.is_empty()
    {
        return Err(EscrowMatchError::EmptyIdentifier);
    }
    if escrow.required_capability_hash.is_empty() {
        return Err(EscrowMatchError::EmptyCapabilityHash);
    }
    if escrow.required_scope != artifact.delivered_scope {
        return Ok(MatchResult::RefundRequired {
            reason: MismatchReason::ScopeMismatch {
                required: escrow.required_scope,
                delivered: artifact.delivered_scope,
            },
        });
    }
    if escrow.required_capability_hash != artifact.delivered_capability_hash {
        return Ok(MatchResult::RefundRequired {
            reason: MismatchReason::CapabilityMismatch {
                required: escrow.required_capability_hash.clone(),
                delivered: artifact.delivered_capability_hash.clone(),
            },
        });
    }
    Ok(MatchResult::Release {
        release_units: escrow.funded_units,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn esc(scope: EconomyScope, cap: &str, units: u64) -> EscrowContext {
        EscrowContext {
            escrow_id: "esc1".into(),
            buyer_id: "buyer".into(),
            seller_id: "seller".into(),
            required_scope: scope,
            required_capability_hash: cap.into(),
            funded_units: units,
        }
    }

    fn art(scope: EconomyScope, cap: &str) -> DeliveredArtifact {
        DeliveredArtifact {
            artifact_id: "art1".into(),
            delivered_scope: scope,
            delivered_capability_hash: cap.into(),
        }
    }

    #[test]
    fn g8_required_scope_capability_match_releases() {
        let e = esc(EconomyScope::Required, "cap:A", 1_000);
        let a = art(EconomyScope::Required, "cap:A");
        let got = check_scope_match(&e, &a).unwrap();
        assert_eq!(
            got,
            MatchResult::Release {
                release_units: 1_000
            }
        );
    }

    #[test]
    fn g8_meta_scope_match_also_releases() {
        // Scope match is scope match; MetaOnly escrow with MetaOnly delivery = ok.
        let e = esc(EconomyScope::MetaOnly, "cap:A", 500);
        let a = art(EconomyScope::MetaOnly, "cap:A");
        let got = check_scope_match(&e, &a).unwrap();
        assert_eq!(got, MatchResult::Release { release_units: 500 });
    }

    #[test]
    fn g8_required_funded_meta_delivered_refund() {
        let e = esc(EconomyScope::Required, "cap:A", 1_000);
        let a = art(EconomyScope::MetaOnly, "cap:A");
        let got = check_scope_match(&e, &a).unwrap();
        assert_eq!(
            got,
            MatchResult::RefundRequired {
                reason: MismatchReason::ScopeMismatch {
                    required: EconomyScope::Required,
                    delivered: EconomyScope::MetaOnly,
                }
            }
        );
    }

    #[test]
    fn g8_meta_funded_required_delivered_refund() {
        let e = esc(EconomyScope::MetaOnly, "cap:A", 10);
        let a = art(EconomyScope::Required, "cap:A");
        let got = check_scope_match(&e, &a).unwrap();
        assert!(matches!(
            got,
            MatchResult::RefundRequired {
                reason: MismatchReason::ScopeMismatch { .. }
            }
        ));
    }

    #[test]
    fn g8_scope_match_capability_mismatch_refund() {
        let e = esc(EconomyScope::Required, "cap:A", 1_000);
        let a = art(EconomyScope::Required, "cap:B");
        let got = check_scope_match(&e, &a).unwrap();
        match got {
            MatchResult::RefundRequired {
                reason:
                    MismatchReason::CapabilityMismatch {
                        required,
                        delivered,
                    },
            } => {
                assert_eq!(required, "cap:A");
                assert_eq!(delivered, "cap:B");
            }
            other => panic!("expected CapabilityMismatch, got {:?}", other),
        }
    }

    #[test]
    fn g8_scope_checked_before_capability() {
        // Both mismatched: scope error takes priority (cheaper check first).
        let e = esc(EconomyScope::Required, "cap:A", 1_000);
        let a = art(EconomyScope::MetaOnly, "cap:B");
        let got = check_scope_match(&e, &a).unwrap();
        assert!(matches!(
            got,
            MatchResult::RefundRequired {
                reason: MismatchReason::ScopeMismatch { .. }
            }
        ));
    }

    #[test]
    fn g8_zero_funded_units_still_classifies() {
        let e = esc(EconomyScope::Required, "cap:A", 0);
        let a = art(EconomyScope::Required, "cap:A");
        let got = check_scope_match(&e, &a).unwrap();
        // Zero release is valid — caller may skip the actual transfer.
        assert_eq!(got, MatchResult::Release { release_units: 0 });
    }

    #[test]
    fn g8_empty_identifier_rejected() {
        let mut e = esc(EconomyScope::Required, "cap:A", 1);
        e.escrow_id = "".into();
        assert!(matches!(
            check_scope_match(&e, &art(EconomyScope::Required, "cap:A")),
            Err(EscrowMatchError::EmptyIdentifier)
        ));

        let mut a = art(EconomyScope::Required, "cap:A");
        a.artifact_id = "".into();
        assert!(matches!(
            check_scope_match(&esc(EconomyScope::Required, "cap:A", 1), &a),
            Err(EscrowMatchError::EmptyIdentifier)
        ));
    }

    #[test]
    fn g8_empty_capability_hash_rejected() {
        let e = esc(EconomyScope::Required, "", 1);
        assert!(matches!(
            check_scope_match(&e, &art(EconomyScope::Required, "cap:A")),
            Err(EscrowMatchError::EmptyCapabilityHash)
        ));
    }
}
