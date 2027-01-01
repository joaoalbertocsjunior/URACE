//! G7 — Buyer defect refund path.
//!
//! When a borrow turns out defective (missing capability, broken behaviour,
//! failed post-ship qualification), the buyer files a refund claim within
//! `max_claim_window_epochs`. This module classifies the claim and returns
//! the refund amount by applying the grade-specific bps to the paid fee.
//!
//! Policy only — caller owns the payout wiring and the escrow draw.
//!
//! Three grades of defect, in ascending severity:
//!   `Minor`  → refund `minor_bps`  of fee (default 2_500 bps / 25%)
//!   `Major`  → refund `major_bps`  of fee (default 6_000 bps / 60%)
//!   `Total`  → refund `total_bps`  of fee (default 10_000 bps / 100%)
//!
//! Claims filed after the window are denied as stale; zero-fee borrows
//! produce a zero-unit refund decision.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DefectGrade {
    Minor,
    Major,
    Total,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefectClaim {
    pub buyer_id: String,
    pub feature_hash: String,
    pub defect_grade: DefectGrade,
    pub gross_fee_units: u64,
    pub borrow_epoch: u64,
    pub claim_epoch: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RefundConfig {
    pub max_claim_window_epochs: u64,
    pub minor_bps: u32,
    pub major_bps: u32,
    pub total_bps: u32,
}

impl Default for RefundConfig {
    fn default() -> Self {
        Self {
            max_claim_window_epochs: 14,
            minor_bps: 2_500,
            major_bps: 6_000,
            total_bps: 10_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefundDecision {
    /// Approved. Caller pays `units` back to `buyer_id`.
    Approved { units: u64, grade_bps: u32 },
    /// Zero-fee borrow — nothing to refund.
    Zero,
    /// Claim filed outside the window.
    Stale { elapsed_epochs: u64, window: u64 },
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum RefundError {
    #[error("empty buyer or feature identifier")]
    EmptyIdentifier,
    #[error("claim epoch {claim} is earlier than borrow epoch {borrow}")]
    TimeReversal { claim: u64, borrow: u64 },
    #[error("grade bps = {bps} must be ≤ 10_000")]
    OverGradeBps { bps: u32 },
}

fn grade_bps(grade: DefectGrade, cfg: &RefundConfig) -> u32 {
    match grade {
        DefectGrade::Minor => cfg.minor_bps,
        DefectGrade::Major => cfg.major_bps,
        DefectGrade::Total => cfg.total_bps,
    }
}

pub fn classify_refund(
    claim: &DefectClaim,
    cfg: &RefundConfig,
) -> Result<RefundDecision, RefundError> {
    if claim.buyer_id.is_empty() || claim.feature_hash.is_empty() {
        return Err(RefundError::EmptyIdentifier);
    }
    if claim.claim_epoch < claim.borrow_epoch {
        return Err(RefundError::TimeReversal {
            claim: claim.claim_epoch,
            borrow: claim.borrow_epoch,
        });
    }
    for bps in [cfg.minor_bps, cfg.major_bps, cfg.total_bps] {
        if bps > 10_000 {
            return Err(RefundError::OverGradeBps { bps });
        }
    }
    let elapsed = claim.claim_epoch - claim.borrow_epoch;
    if elapsed > cfg.max_claim_window_epochs {
        return Ok(RefundDecision::Stale {
            elapsed_epochs: elapsed,
            window: cfg.max_claim_window_epochs,
        });
    }
    if claim.gross_fee_units == 0 {
        return Ok(RefundDecision::Zero);
    }
    let bps = grade_bps(claim.defect_grade, cfg);
    let units = ((claim.gross_fee_units as u128).saturating_mul(bps as u128) / 10_000) as u64;
    Ok(RefundDecision::Approved {
        units,
        grade_bps: bps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(grade: DefectGrade, fee: u64, borrow: u64, claim: u64) -> DefectClaim {
        DefectClaim {
            buyer_id: "buyer".into(),
            feature_hash: "F1".into(),
            defect_grade: grade,
            gross_fee_units: fee,
            borrow_epoch: borrow,
            claim_epoch: claim,
        }
    }

    #[test]
    fn g7_minor_refund_default_rate() {
        let cfg = RefundConfig::default();
        let got = classify_refund(&c(DefectGrade::Minor, 10_000, 1, 2), &cfg).unwrap();
        assert_eq!(
            got,
            RefundDecision::Approved {
                units: 2_500,
                grade_bps: 2_500
            }
        );
    }

    #[test]
    fn g7_major_refund_default_rate() {
        let cfg = RefundConfig::default();
        let got = classify_refund(&c(DefectGrade::Major, 10_000, 1, 2), &cfg).unwrap();
        assert_eq!(
            got,
            RefundDecision::Approved {
                units: 6_000,
                grade_bps: 6_000
            }
        );
    }

    #[test]
    fn g7_total_refund_default_rate() {
        let cfg = RefundConfig::default();
        let got = classify_refund(&c(DefectGrade::Total, 10_000, 1, 2), &cfg).unwrap();
        assert_eq!(
            got,
            RefundDecision::Approved {
                units: 10_000,
                grade_bps: 10_000
            }
        );
    }

    #[test]
    fn g7_claim_outside_window_stale() {
        let cfg = RefundConfig::default();
        // borrow at 0, claim at 15 → elapsed 15 > window 14.
        let got = classify_refund(&c(DefectGrade::Total, 10_000, 0, 15), &cfg).unwrap();
        assert_eq!(
            got,
            RefundDecision::Stale {
                elapsed_epochs: 15,
                window: 14
            }
        );
    }

    #[test]
    fn g7_claim_at_exact_window_boundary_approved() {
        let cfg = RefundConfig::default();
        let got = classify_refund(&c(DefectGrade::Minor, 10_000, 0, 14), &cfg).unwrap();
        assert!(matches!(got, RefundDecision::Approved { .. }));
    }

    #[test]
    fn g7_same_epoch_claim_approved() {
        let cfg = RefundConfig::default();
        let got = classify_refund(&c(DefectGrade::Major, 10_000, 7, 7), &cfg).unwrap();
        assert!(matches!(got, RefundDecision::Approved { .. }));
    }

    #[test]
    fn g7_zero_fee_yields_zero_decision() {
        let cfg = RefundConfig::default();
        let got = classify_refund(&c(DefectGrade::Total, 0, 1, 2), &cfg).unwrap();
        assert_eq!(got, RefundDecision::Zero);
    }

    #[test]
    fn g7_time_reversal_rejected() {
        let cfg = RefundConfig::default();
        let got = classify_refund(&c(DefectGrade::Minor, 10_000, 10, 5), &cfg);
        assert!(matches!(got, Err(RefundError::TimeReversal { .. })));
    }

    #[test]
    fn g7_empty_identifier_rejected() {
        let cfg = RefundConfig::default();
        let mut claim = c(DefectGrade::Minor, 10_000, 1, 2);
        claim.buyer_id = "".into();
        assert!(matches!(
            classify_refund(&claim, &cfg),
            Err(RefundError::EmptyIdentifier)
        ));
    }

    #[test]
    fn g7_over_grade_bps_rejected() {
        let cfg = RefundConfig {
            max_claim_window_epochs: 14,
            minor_bps: 2_500,
            major_bps: 10_001,
            total_bps: 10_000,
        };
        assert!(matches!(
            classify_refund(&c(DefectGrade::Minor, 100, 1, 2), &cfg),
            Err(RefundError::OverGradeBps { bps: 10_001 })
        ));
    }

    #[test]
    fn g7_custom_bps_respected() {
        let cfg = RefundConfig {
            max_claim_window_epochs: 14,
            minor_bps: 1_000,
            major_bps: 5_000,
            total_bps: 9_500,
        };
        let got = classify_refund(&c(DefectGrade::Total, 20_000, 1, 2), &cfg).unwrap();
        assert_eq!(
            got,
            RefundDecision::Approved {
                units: 19_000,
                grade_bps: 9_500
            }
        );
    }

    #[test]
    fn g7_large_fee_does_not_overflow() {
        let cfg = RefundConfig::default();
        let got = classify_refund(&c(DefectGrade::Total, u64::MAX, 1, 2), &cfg).unwrap();
        // 100% of u64::MAX fits.
        assert!(matches!(got, RefundDecision::Approved { .. }));
    }
}
