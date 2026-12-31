//! Borrow quality + savings guarantee (economic non-regression invariant).
//!
//! Enforces, for every borrow quote, two inequalities relative to the
//! "call the executor directly" alternative:
//!
//!   quality:  urace_borrow_quality(set)  >=  executor_direct_quality
//!   cost:     urace_borrow_cost(set)     <   executor_direct_cost
//!
//! Signs must hold simultaneously. Either violation causes rejection —
//! the market may never return a quote that is strictly worse than
//! bypassing the market. Lands with FairQuote (`fair_quote.rs`).

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::fair_quote::{FairQuote, FairQuoteError};

/// Executor-direct reference used as the parity baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutorDirectRef {
    /// Median cost of the equivalent-scope executor call in UCR, over
    /// `executor_median_window_epochs` recent samples.
    pub direct_cost_ucr: u64,
    /// Quality score (bps) the executor call is expected to achieve
    /// unaided by URACE verification + conformance replay.
    pub direct_quality_bps: u32,
    /// Median window used for `direct_cost_ucr`; included for audit.
    pub median_window_epochs: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualitySavingsOutcome {
    pub priced_ucr: u64,
    pub quality_bps: u32,
    pub savings_ucr: i64,
    pub quality_delta_bps: i32,
}

#[derive(Debug, Error, PartialEq)]
pub enum QualityGateError {
    #[error("FairQuote validation failed: {0}")]
    InvalidQuote(#[from] FairQuoteError),
    /// Quote quality is strictly below the executor-direct baseline.
    #[error("quality regression: urace={urace_bps} < executor_direct={executor_bps}")]
    QualityRegression { urace_bps: u32, executor_bps: u32 },
    /// Quote cost is not strictly less than the executor-direct baseline.
    #[error("cost non-saving: urace={urace_ucr} >= executor_direct={executor_ucr}")]
    CostNonSaving { urace_ucr: u64, executor_ucr: u64 },
    /// Executor-direct reference is unusable.
    #[error("executor-direct reference has zero cost; cannot evaluate parity")]
    ZeroReference,
}

/// Evaluate the parity guarantee for `quote` against `exec_ref`.
///
/// Returns `Ok(QualitySavingsOutcome)` iff BOTH invariants hold:
///
///   quality_bps >= exec_ref.direct_quality_bps
///   priced_ucr  <  exec_ref.direct_cost_ucr
///
/// Otherwise returns the most specific error; the market MUST surface the
/// error rather than quoting a strictly-worse alternative.
pub fn check_quality_and_savings(
    quote: &FairQuote,
    exec_ref: &ExecutorDirectRef,
) -> Result<QualitySavingsOutcome, QualityGateError> {
    quote.validate()?;

    if exec_ref.direct_cost_ucr == 0 {
        return Err(QualityGateError::ZeroReference);
    }

    let priced = quote.priced_ucr();
    let quality = quote.quality_score_bps();

    if quality < exec_ref.direct_quality_bps {
        return Err(QualityGateError::QualityRegression {
            urace_bps: quality,
            executor_bps: exec_ref.direct_quality_bps,
        });
    }

    if priced >= exec_ref.direct_cost_ucr {
        return Err(QualityGateError::CostNonSaving {
            urace_ucr: priced,
            executor_ucr: exec_ref.direct_cost_ucr,
        });
    }

    let savings = (exec_ref.direct_cost_ucr as i64) - (priced as i64);
    let quality_delta = (quality as i32) - (exec_ref.direct_quality_bps as i32);

    Ok(QualitySavingsOutcome {
        priced_ucr: priced,
        quality_bps: quality,
        savings_ucr: savings,
        quality_delta_bps: quality_delta,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fair_quote::{
        DeprecationState, DriftBondState, EconomyScope, EvidenceGrade, SettlementRail,
        SubsidyPhase, FAIR_QUOTE_SCHEMA_VERSION,
    };

    fn quote_with_base(base: u64, grade: EvidenceGrade) -> FairQuote {
        FairQuote {
            schema_version: FAIR_QUOTE_SCHEMA_VERSION,
            base_price_ucr: base,
            evidence_grade: grade,
            composition_depth: 1,
            economy_scope: EconomyScope::P2POnly,
            settlement_rail: SettlementRail::EvmUsdc,
            relay_hops: 1,
            mint_vesting_unvested_pct: 10,
            subsidy_phase: SubsidyPhase::SteadyState,
            drift_bond_state: DriftBondState::Bonded,
            anti_manip_floor_applied: false,
            executor_median_ceiling_applied: true,
            burn_supply_delta_bps: 0,
            peg_rate_drift_bps: 0,
            equity_concentration_bps: 0,
            dust_redistribution_units: 0,
            sybil_weight_bps: 10_000,
            deprecation_state: DeprecationState::Active,
            time_delta_epochs: 10,
        }
    }

    #[test]
    fn parity_holds_under_baseline() {
        let q = quote_with_base(50_000, EvidenceGrade::E4);
        let r = ExecutorDirectRef {
            direct_cost_ucr: 200_000,
            direct_quality_bps: 5_000,
            median_window_epochs: 30,
        };
        let out = check_quality_and_savings(&q, &r).expect("parity should hold");
        assert!(out.savings_ucr > 0);
        assert!(out.quality_delta_bps >= 0);
    }

    #[test]
    fn quality_regression_rejected() {
        let q = quote_with_base(50_000, EvidenceGrade::E0); // low grade → low quality
        let r = ExecutorDirectRef {
            direct_cost_ucr: 200_000,
            direct_quality_bps: 9_000, // executor baseline very high
            median_window_epochs: 30,
        };
        let err = check_quality_and_savings(&q, &r).unwrap_err();
        assert!(matches!(err, QualityGateError::QualityRegression { .. }));
    }

    #[test]
    fn cost_non_saving_rejected() {
        let q = quote_with_base(300_000, EvidenceGrade::E4); // priced above executor
        let r = ExecutorDirectRef {
            direct_cost_ucr: 200_000,
            direct_quality_bps: 5_000,
            median_window_epochs: 30,
        };
        let err = check_quality_and_savings(&q, &r).unwrap_err();
        assert!(matches!(err, QualityGateError::CostNonSaving { .. }));
    }

    #[test]
    fn zero_reference_rejected() {
        let q = quote_with_base(50_000, EvidenceGrade::E4);
        let r = ExecutorDirectRef {
            direct_cost_ucr: 0,
            direct_quality_bps: 5_000,
            median_window_epochs: 30,
        };
        let err = check_quality_and_savings(&q, &r).unwrap_err();
        assert_eq!(err, QualityGateError::ZeroReference);
    }

    #[test]
    fn deprecated_force_rejected_before_parity() {
        let mut q = quote_with_base(50_000, EvidenceGrade::E4);
        q.deprecation_state = DeprecationState::Force;
        let r = ExecutorDirectRef {
            direct_cost_ucr: 200_000,
            direct_quality_bps: 5_000,
            median_window_epochs: 30,
        };
        let err = check_quality_and_savings(&q, &r).unwrap_err();
        assert!(matches!(
            err,
            QualityGateError::InvalidQuote(FairQuoteError::DeprecatedFeature)
        ));
    }
}
