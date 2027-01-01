//! G3 — Bootstrap subsidy cap as % of pool.
//!
//! Total subsidies paid inside a rolling window must stay under a
//! configured fraction of the pool reserve. If the window's cumulative
//! payout reaches `pool_size_units × max_subsidy_bps_of_pool / 10_000`,
//! further subsidy requests are refused until the window rolls.
//!
//! Pure policy: the caller tracks `paid_window_units` externally and asks
//! this module to classify the next request.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubsidyCapConfig {
    /// Max fraction of the pool spendable on subsidy in one window, in bps.
    pub max_subsidy_bps_of_pool: u32,
    /// Window length. Advisory — the caller enforces the rollover.
    pub window_epochs: u64,
}

impl Default for SubsidyCapConfig {
    fn default() -> Self {
        Self {
            max_subsidy_bps_of_pool: 1_000,
            window_epochs: 90,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapStatus {
    /// Request may proceed; `remaining_units` can still be spent this window.
    Allowed { remaining_units: u64 },
    /// Window budget consumed; refuse the request.
    Exhausted { paid_units: u64, cap_units: u64 },
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum SubsidyCapError {
    #[error("max_subsidy_bps_of_pool = {bps} must be ≤ 10_000")]
    OverCap { bps: u32 },
}

/// Check whether a new subsidy request fits under the window cap.
///
/// `request_units` is the amount the caller wants to pay next. The result
/// classifies the window state *after* the request would be charged.
pub fn evaluate_subsidy_cap(
    paid_window_units: u64,
    request_units: u64,
    pool_size_units: u64,
    cfg: &SubsidyCapConfig,
) -> Result<CapStatus, SubsidyCapError> {
    if cfg.max_subsidy_bps_of_pool > 10_000 {
        return Err(SubsidyCapError::OverCap {
            bps: cfg.max_subsidy_bps_of_pool,
        });
    }
    let cap: u64 = ((pool_size_units as u128).saturating_mul(cfg.max_subsidy_bps_of_pool as u128)
        / 10_000) as u64;
    let after = paid_window_units.saturating_add(request_units);
    if after > cap {
        return Ok(CapStatus::Exhausted {
            paid_units: paid_window_units,
            cap_units: cap,
        });
    }
    Ok(CapStatus::Allowed {
        remaining_units: cap - after,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> SubsidyCapConfig {
        SubsidyCapConfig::default()
    }

    #[test]
    fn g3_zero_paid_zero_request_allows_full_cap() {
        let got = evaluate_subsidy_cap(0, 0, 1_000_000, &cfg()).unwrap();
        // cap = 1_000_000 × 1_000 / 10_000 = 100_000
        assert_eq!(
            got,
            CapStatus::Allowed {
                remaining_units: 100_000
            }
        );
    }

    #[test]
    fn g3_request_within_cap_allowed() {
        let got = evaluate_subsidy_cap(10_000, 20_000, 1_000_000, &cfg()).unwrap();
        // cap = 100_000; after = 30_000; remaining = 70_000
        assert_eq!(
            got,
            CapStatus::Allowed {
                remaining_units: 70_000
            }
        );
    }

    #[test]
    fn g3_request_at_exact_cap_allowed() {
        let got = evaluate_subsidy_cap(0, 100_000, 1_000_000, &cfg()).unwrap();
        assert_eq!(got, CapStatus::Allowed { remaining_units: 0 });
    }

    #[test]
    fn g3_request_one_over_cap_exhausted() {
        let got = evaluate_subsidy_cap(0, 100_001, 1_000_000, &cfg()).unwrap();
        assert_eq!(
            got,
            CapStatus::Exhausted {
                paid_units: 0,
                cap_units: 100_000
            }
        );
    }

    #[test]
    fn g3_already_exhausted_rejects_zero_request() {
        let got = evaluate_subsidy_cap(100_001, 0, 1_000_000, &cfg()).unwrap();
        assert!(matches!(got, CapStatus::Exhausted { .. }));
    }

    #[test]
    fn g3_zero_pool_has_zero_cap() {
        let got = evaluate_subsidy_cap(0, 1, 0, &cfg()).unwrap();
        assert_eq!(
            got,
            CapStatus::Exhausted {
                paid_units: 0,
                cap_units: 0
            }
        );
    }

    #[test]
    fn g3_over_bps_config_rejected() {
        let c = SubsidyCapConfig {
            max_subsidy_bps_of_pool: 10_001,
            window_epochs: 1,
        };
        assert!(matches!(
            evaluate_subsidy_cap(0, 0, 100, &c),
            Err(SubsidyCapError::OverCap { .. })
        ));
    }

    #[test]
    fn g3_custom_bps_respected() {
        // 5% cap → cap = 50; after 40 request allowed, 60 exhausted.
        let c = SubsidyCapConfig {
            max_subsidy_bps_of_pool: 500,
            window_epochs: 1,
        };
        assert!(matches!(
            evaluate_subsidy_cap(0, 40, 1_000, &c).unwrap(),
            CapStatus::Allowed { .. }
        ));
        assert!(matches!(
            evaluate_subsidy_cap(0, 60, 1_000, &c).unwrap(),
            CapStatus::Exhausted { .. }
        ));
    }
}
