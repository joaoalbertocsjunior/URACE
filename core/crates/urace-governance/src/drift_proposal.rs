//! Drift emergency breaker — Drift #G.
//!
//! Tracks per-epoch bond-slash rates from `urace-economics::DriftBondLedger`
//! and trips an `EmergencyAction::FreezeMinting`-style proposal when the
//! slash rate exceeds a configured threshold for `consecutive_epochs` in a
//! row.
//!
//! The breaker itself does **not** apply the freeze — it only reports a
//! `DriftBreakerTrip`. The runtime feeds the trip into
//! [`EmergencyDispatcher::on_breaker_trip`] so the existing auto-proposer
//! path (`AUTO_PROPOSER_ID`) creates the governance proposal under the same
//! PDP-restricted principal as every other breaker.
//!
//! # Invariants
//! - Monotonic epochs: `record_epoch(e)` rejects `e <= last_recorded_epoch`.
//! - No float: slash ratios computed as integer bps. Zero-total epoch counts
//!   as zero bps (not NaN).
//! - Fail-closed: a malformed config (threshold > 10_000 bps or
//!   `consecutive_epochs == 0`) refuses to construct.
//! - Deterministic: `BTreeMap` for history; no wall clock.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

/// Maximum breaker threshold in basis points (100% slashed bonds).
pub const MAX_SLASH_BPS: u16 = 10_000;

/// Configuration for the drift emergency breaker. All fields carry serde
/// defaults so older state files remain readable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriftBreakerConfig {
    /// Fraction of posted bond value slashed in an epoch that counts as a
    /// "hot" epoch. Expressed in basis points; 2_000 bps = 20%.
    #[serde(default = "default_threshold_bps")]
    pub slash_rate_bps_threshold: u16,
    /// Number of consecutive hot epochs that trip the breaker. 1 = immediate.
    #[serde(default = "default_consecutive_epochs")]
    pub consecutive_epochs: u32,
}

const fn default_threshold_bps() -> u16 {
    2_000
}
const fn default_consecutive_epochs() -> u32 {
    3
}

impl Default for DriftBreakerConfig {
    fn default() -> Self {
        Self {
            slash_rate_bps_threshold: default_threshold_bps(),
            consecutive_epochs: default_consecutive_epochs(),
        }
    }
}

impl DriftBreakerConfig {
    /// Validate the config. Fails closed on out-of-range values.
    pub fn validate(&self) -> Result<(), DriftBreakerError> {
        if self.slash_rate_bps_threshold > MAX_SLASH_BPS {
            return Err(DriftBreakerError::ThresholdOutOfRange {
                got: self.slash_rate_bps_threshold,
            });
        }
        if self.consecutive_epochs == 0 {
            return Err(DriftBreakerError::ConsecutiveEpochsZero);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum DriftBreakerError {
    #[error("threshold {got} bps exceeds MAX_SLASH_BPS ({MAX_SLASH_BPS})")]
    ThresholdOutOfRange { got: u16 },
    #[error("consecutive_epochs must be > 0")]
    ConsecutiveEpochsZero,
    #[error("epoch {got} does not advance past last recorded {last}")]
    EpochRegression { last: u64, got: u64 },
}

/// One epoch's slash accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpochSlashRecord {
    pub epoch: u64,
    pub bonded_units: u64,
    pub slashed_units: u64,
    pub slash_rate_bps: u16,
    pub hot: bool,
}

/// Reason the breaker tripped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum DriftBreakerReason {
    /// `consecutive_epochs` in a row exceeded the threshold.
    ConsecutiveHotEpochs {
        consecutive: u32,
        threshold_bps: u16,
        latest_rate_bps: u16,
    },
}

/// The breaker trip record. Fed directly to
/// `EmergencyDispatcher::on_breaker_trip`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriftBreakerTrip {
    pub breaker_id: String,
    pub epoch: u64,
    pub reason: DriftBreakerReason,
}

/// Breaker state and history. Caller feeds one epoch at a time.
#[derive(Debug, Clone)]
pub struct DriftBreakerLedger {
    config: DriftBreakerConfig,
    history: BTreeMap<u64, EpochSlashRecord>,
    consecutive_hot: u32,
    tripped: Option<DriftBreakerTrip>,
    last_recorded_epoch: Option<u64>,
}

impl DriftBreakerLedger {
    /// Open with a validated config. Fails closed on invalid config.
    pub fn new(config: DriftBreakerConfig) -> Result<Self, DriftBreakerError> {
        config.validate()?;
        Ok(Self {
            config,
            history: BTreeMap::new(),
            consecutive_hot: 0,
            tripped: None,
            last_recorded_epoch: None,
        })
    }

    pub fn config(&self) -> &DriftBreakerConfig {
        &self.config
    }

    pub fn history(&self) -> &BTreeMap<u64, EpochSlashRecord> {
        &self.history
    }

    pub fn is_tripped(&self) -> bool {
        self.tripped.is_some()
    }

    pub fn tripped(&self) -> Option<&DriftBreakerTrip> {
        self.tripped.as_ref()
    }

    pub fn consecutive_hot(&self) -> u32 {
        self.consecutive_hot
    }

    /// Record one epoch's bond vs. slash totals. Returns `Some(trip)` on the
    /// transition from pending to tripped; returns `None` on steady-state hot
    /// or cold epochs. Once tripped, subsequent calls return `None` (the
    /// breaker is sticky; operator must reset via `reset_after_dispatch`).
    pub fn record_epoch(
        &mut self,
        epoch: u64,
        bonded_units: u64,
        slashed_units: u64,
        breaker_id: &str,
    ) -> Result<Option<DriftBreakerTrip>, DriftBreakerError> {
        if let Some(last) = self.last_recorded_epoch {
            if epoch <= last {
                return Err(DriftBreakerError::EpochRegression { last, got: epoch });
            }
        }

        let slash_rate_bps = compute_slash_rate_bps(bonded_units, slashed_units);
        let hot = slash_rate_bps >= self.config.slash_rate_bps_threshold;

        let record = EpochSlashRecord {
            epoch,
            bonded_units,
            slashed_units,
            slash_rate_bps,
            hot,
        };
        self.history.insert(epoch, record);
        self.last_recorded_epoch = Some(epoch);

        if self.tripped.is_some() {
            return Ok(None);
        }

        if hot {
            self.consecutive_hot = self.consecutive_hot.saturating_add(1);
        } else {
            self.consecutive_hot = 0;
        }

        if self.consecutive_hot >= self.config.consecutive_epochs {
            let trip = DriftBreakerTrip {
                breaker_id: breaker_id.to_owned(),
                epoch,
                reason: DriftBreakerReason::ConsecutiveHotEpochs {
                    consecutive: self.consecutive_hot,
                    threshold_bps: self.config.slash_rate_bps_threshold,
                    latest_rate_bps: slash_rate_bps,
                },
            };
            self.tripped = Some(trip.clone());
            return Ok(Some(trip));
        }
        Ok(None)
    }

    /// Clear the tripped flag so subsequent cold epochs can retrigger the
    /// breaker. Governance calls this after the freeze proposal has been
    /// activated so a second trip can fire if drift stays hot. Does not
    /// erase history.
    pub fn reset_after_dispatch(&mut self) {
        self.tripped = None;
        self.consecutive_hot = 0;
    }
}

/// Compute slash rate in integer basis points. A zero-total epoch counts as
/// zero bps (not NaN). Caps at `MAX_SLASH_BPS` so later `>=` comparisons are
/// bounded.
fn compute_slash_rate_bps(bonded_units: u64, slashed_units: u64) -> u16 {
    if bonded_units == 0 {
        return 0;
    }
    let slashed = slashed_units.min(bonded_units);
    // (slashed * 10_000) / bonded in u128 to avoid overflow for bonded up to 2^64-1.
    let bps = (u128::from(slashed) * u128::from(MAX_SLASH_BPS)) / u128::from(bonded_units);
    u16::try_from(bps).unwrap_or(MAX_SLASH_BPS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(threshold: u16, consec: u32) -> DriftBreakerConfig {
        DriftBreakerConfig {
            slash_rate_bps_threshold: threshold,
            consecutive_epochs: consec,
        }
    }

    #[test]
    fn config_defaults_valid() {
        let c = DriftBreakerConfig::default();
        assert!(c.validate().is_ok());
        assert_eq!(c.slash_rate_bps_threshold, 2_000);
        assert_eq!(c.consecutive_epochs, 3);
    }

    #[test]
    fn config_rejects_out_of_range() {
        let c = cfg(10_001, 1);
        assert!(matches!(
            c.validate(),
            Err(DriftBreakerError::ThresholdOutOfRange { .. })
        ));
        let c = cfg(100, 0);
        assert!(matches!(
            c.validate(),
            Err(DriftBreakerError::ConsecutiveEpochsZero)
        ));
    }

    #[test]
    fn compute_slash_rate_handles_edge_cases() {
        assert_eq!(compute_slash_rate_bps(0, 0), 0);
        assert_eq!(compute_slash_rate_bps(0, 100), 0);
        assert_eq!(compute_slash_rate_bps(1_000, 0), 0);
        assert_eq!(compute_slash_rate_bps(1_000, 500), 5_000);
        assert_eq!(compute_slash_rate_bps(1_000, 1_000), MAX_SLASH_BPS);
        assert_eq!(compute_slash_rate_bps(1_000, 9_999), MAX_SLASH_BPS);
    }

    #[test]
    fn cold_epochs_never_trip() {
        let mut l = DriftBreakerLedger::new(cfg(2_000, 3)).unwrap();
        for e in 1..=10u64 {
            let out = l.record_epoch(e, 1_000, 100, "b").unwrap();
            assert!(out.is_none());
        }
        assert!(!l.is_tripped());
        assert_eq!(l.consecutive_hot(), 0);
    }

    #[test]
    fn non_consecutive_hot_does_not_trip() {
        let mut l = DriftBreakerLedger::new(cfg(2_000, 3)).unwrap();
        l.record_epoch(1, 1_000, 500, "b").unwrap(); // 5_000 hot
        l.record_epoch(2, 1_000, 100, "b").unwrap(); // 1_000 cold
        let out = l.record_epoch(3, 1_000, 500, "b").unwrap(); // hot again
        assert!(out.is_none());
        assert_eq!(l.consecutive_hot(), 1);
        assert!(!l.is_tripped());
    }

    #[test]
    fn consecutive_hot_trips_breaker() {
        let mut l = DriftBreakerLedger::new(cfg(2_000, 3)).unwrap();
        assert!(l.record_epoch(1, 1_000, 500, "b1").unwrap().is_none());
        assert!(l.record_epoch(2, 1_000, 500, "b1").unwrap().is_none());
        let trip = l.record_epoch(3, 1_000, 500, "b1").unwrap().unwrap();
        assert_eq!(trip.breaker_id, "b1");
        assert_eq!(trip.epoch, 3);
        assert!(matches!(
            trip.reason,
            DriftBreakerReason::ConsecutiveHotEpochs { consecutive: 3, .. }
        ));
        assert!(l.is_tripped());
    }

    #[test]
    fn trip_is_sticky_until_reset() {
        let mut l = DriftBreakerLedger::new(cfg(2_000, 2)).unwrap();
        l.record_epoch(1, 1_000, 500, "b").unwrap();
        let trip1 = l.record_epoch(2, 1_000, 500, "b").unwrap();
        assert!(trip1.is_some());
        // Subsequent epochs record history but never re-trip until reset.
        let out = l.record_epoch(3, 1_000, 500, "b").unwrap();
        assert!(out.is_none());
        assert!(l.is_tripped());
        l.reset_after_dispatch();
        assert!(!l.is_tripped());
        assert_eq!(l.consecutive_hot(), 0);
    }

    #[test]
    fn epoch_regression_rejected() {
        let mut l = DriftBreakerLedger::new(cfg(2_000, 2)).unwrap();
        l.record_epoch(5, 1_000, 100, "b").unwrap();
        let err = l.record_epoch(5, 1_000, 100, "b").unwrap_err();
        assert!(matches!(err, DriftBreakerError::EpochRegression { .. }));
        let err = l.record_epoch(4, 1_000, 100, "b").unwrap_err();
        assert!(matches!(err, DriftBreakerError::EpochRegression { .. }));
    }

    #[test]
    fn history_preserved_across_trip() {
        let mut l = DriftBreakerLedger::new(cfg(1_000, 2)).unwrap();
        l.record_epoch(10, 1_000, 500, "b").unwrap();
        l.record_epoch(11, 1_000, 500, "b").unwrap();
        assert_eq!(l.history().len(), 2);
        let e10 = l.history().get(&10).unwrap();
        assert_eq!(e10.slash_rate_bps, 5_000);
        assert!(e10.hot);
    }

    #[test]
    fn serde_roundtrip_trip() {
        let t = DriftBreakerTrip {
            breaker_id: "drift-main".into(),
            epoch: 42,
            reason: DriftBreakerReason::ConsecutiveHotEpochs {
                consecutive: 4,
                threshold_bps: 1_500,
                latest_rate_bps: 7_000,
            },
        };
        let s = serde_json::to_string(&t).unwrap();
        let back: DriftBreakerTrip = serde_json::from_str(&s).unwrap();
        assert_eq!(t, back);
    }

    #[test]
    fn zero_bonded_treated_as_zero_rate() {
        let mut l = DriftBreakerLedger::new(cfg(1, 1)).unwrap();
        let out = l.record_epoch(1, 0, 0, "b").unwrap();
        assert!(out.is_none(), "zero-bonded epoch must be cold (not NaN)");
        assert_eq!(l.consecutive_hot(), 0);
    }
}
