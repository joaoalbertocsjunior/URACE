//! G2 — Investor dilution floor / MetaOnly-siphon insurance.
//!
//! Funders back the Required rail and earn against UCR mints. If too much
//! product activity siphons to the MetaOnly (free) rail, their shares get
//! diluted relative to real demand. G2 installs a measurable floor:
//!
//!   `required_ratio_bps = 10_000 × required_count / (required_count + meta_count)`
//!
//! When that ratio drops below `min_required_ratio_bps`, the floor is
//! breached and the caller is told by how much. The caller then draws
//! from the Insurance sub-pool (owned by `urace-economics::sub_pools`)
//! to make funders whole. G2 only computes the breach magnitude; the
//! payout wiring lives in the caller.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Floor policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DilutionFloorConfig {
    /// Floor ratio of Required borrows over total borrows, in basis points.
    pub min_required_ratio_bps: u32,
    /// Lookback window used by the caller to aggregate counts. Advisory here —
    /// the policy itself works on the counts the caller hands in.
    pub lookback_epochs: u64,
}

impl Default for DilutionFloorConfig {
    fn default() -> Self {
        Self {
            min_required_ratio_bps: 3_000,
            lookback_epochs: 90,
        }
    }
}

/// Floor evaluation outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FloorStatus {
    /// Ratio is at or above the floor.
    Ok { current_ratio_bps: u32 },
    /// Ratio below floor; insurance payout owed proportionally.
    Breached {
        current_ratio_bps: u32,
        floor_bps: u32,
        /// Gap between current and floor, in bps. Caller multiplies against
        /// Insurance pool rules to size the compensating draw.
        gap_bps: u32,
    },
    /// No activity at all — treated as neutral, no breach.
    NoActivity,
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum DilutionFloorError {
    #[error("min_required_ratio_bps = {bps} must be ≤ 10_000")]
    OverFloor { bps: u32 },
}

/// Evaluate the floor against observed borrow counts.
pub fn evaluate_dilution_floor(
    required_count: u64,
    meta_count: u64,
    cfg: &DilutionFloorConfig,
) -> Result<FloorStatus, DilutionFloorError> {
    if cfg.min_required_ratio_bps > 10_000 {
        return Err(DilutionFloorError::OverFloor {
            bps: cfg.min_required_ratio_bps,
        });
    }
    let total = required_count.saturating_add(meta_count);
    if total == 0 {
        return Ok(FloorStatus::NoActivity);
    }
    let ratio = (required_count as u128)
        .saturating_mul(10_000)
        .checked_div(total as u128)
        .unwrap_or(0) as u32;
    if ratio >= cfg.min_required_ratio_bps {
        Ok(FloorStatus::Ok {
            current_ratio_bps: ratio,
        })
    } else {
        Ok(FloorStatus::Breached {
            current_ratio_bps: ratio,
            floor_bps: cfg.min_required_ratio_bps,
            gap_bps: cfg.min_required_ratio_bps - ratio,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> DilutionFloorConfig {
        DilutionFloorConfig::default()
    }

    #[test]
    fn g2_no_activity_reports_no_activity() {
        assert_eq!(
            evaluate_dilution_floor(0, 0, &cfg()).unwrap(),
            FloorStatus::NoActivity,
        );
    }

    #[test]
    fn g2_all_required_at_ceiling() {
        let got = evaluate_dilution_floor(100, 0, &cfg()).unwrap();
        assert_eq!(
            got,
            FloorStatus::Ok {
                current_ratio_bps: 10_000
            }
        );
    }

    #[test]
    fn g2_all_meta_fully_breached() {
        let got = evaluate_dilution_floor(0, 100, &cfg()).unwrap();
        assert_eq!(
            got,
            FloorStatus::Breached {
                current_ratio_bps: 0,
                floor_bps: cfg().min_required_ratio_bps,
                gap_bps: cfg().min_required_ratio_bps,
            }
        );
    }

    #[test]
    fn g2_at_floor_reports_ok() {
        // 30 required / 70 meta → 30% → 3_000 bps == default floor.
        let got = evaluate_dilution_floor(30, 70, &cfg()).unwrap();
        assert_eq!(
            got,
            FloorStatus::Ok {
                current_ratio_bps: 3_000
            }
        );
    }

    #[test]
    fn g2_just_below_floor_breached_with_gap() {
        // 29 / 71 = 29%  → 2_900 bps, 100 bps below floor.
        let got = evaluate_dilution_floor(29, 71, &cfg()).unwrap();
        assert_eq!(
            got,
            FloorStatus::Breached {
                current_ratio_bps: 2_900,
                floor_bps: 3_000,
                gap_bps: 100,
            }
        );
    }

    #[test]
    fn g2_over_floor_config_rejected() {
        let c = DilutionFloorConfig {
            min_required_ratio_bps: 10_001,
            lookback_epochs: 1,
        };
        assert!(matches!(
            evaluate_dilution_floor(1, 1, &c),
            Err(DilutionFloorError::OverFloor { .. })
        ));
    }

    #[test]
    fn g2_large_counts_do_not_overflow() {
        let got = evaluate_dilution_floor(1_000_000_000, 2_000_000_000, &cfg()).unwrap();
        // ratio ≈ 33.3% → 3_333 bps, Ok.
        assert!(matches!(got, FloorStatus::Ok { current_ratio_bps } if current_ratio_bps >= 3_000));
    }

    #[test]
    fn g2_custom_floor_respected() {
        let c = DilutionFloorConfig {
            min_required_ratio_bps: 5_000,
            lookback_epochs: 1,
        };
        let got = evaluate_dilution_floor(40, 60, &c).unwrap();
        assert!(matches!(got, FloorStatus::Breached { gap_bps: 1_000, .. }));
    }
}
