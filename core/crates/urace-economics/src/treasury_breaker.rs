//! Treasury-level net-flow circuit breaker.
//!
//! Distinct from the per-provider breaker in urace-runtime.
//! Monitors epoch-by-epoch treasury net flow and reserve ratio.
//! Trips on N consecutive negative-flow epochs OR if reserve_ratio drops below floor.
//! Recovery requires M consecutive positive-flow epochs or governance force-close.

use std::collections::{BTreeSet, VecDeque};
use urace_config::TreasuryBreakerConfig;
use urace_types::EconomyScope;

/// Net flow for one epoch across all treasury pools.
#[derive(Debug, Clone)]
pub struct EpochFlowSample {
    pub epoch: u64,
    pub deposits_units: u64,
    pub borrow_fees_units: u64,
    pub settlement_fees_units: u64,
    pub redemptions_units: u64,
    pub subsidies_units: u64,
    pub payouts_units: u64,
}

impl EpochFlowSample {
    /// Net inflow. Positive = pool growing; negative = pool shrinking.
    pub fn net_units(&self) -> i128 {
        (self.deposits_units as i128
            + self.borrow_fees_units as i128
            + self.settlement_fees_units as i128)
            - (self.redemptions_units as i128
                + self.subsidies_units as i128
                + self.payouts_units as i128)
    }
}

/// Breaker state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreasuryBreakerState {
    /// Normal operation.
    Closed,
    /// Breaker has tripped — minting is frozen.
    Open,
    /// Recovering: N positive-flow epochs seen since tripping.
    Recovering { positive_epochs: u64 },
}

/// Treasury-level circuit breaker.
pub struct TreasuryBreaker {
    state: TreasuryBreakerState,
    config: TreasuryBreakerConfig,
    /// Rolling window of recent epoch samples (capped at max(trip_window, recovery_window)).
    history: VecDeque<EpochFlowSample>,
    opened_at_epoch: Option<u64>,
    /// Epochs already processed — guards against double-trip from replayed signals.
    recorded_epochs: BTreeSet<u64>,
}

impl TreasuryBreaker {
    pub fn new(config: TreasuryBreakerConfig) -> Self {
        Self {
            state: TreasuryBreakerState::Closed,
            config,
            history: VecDeque::new(),
            opened_at_epoch: None,
            recorded_epochs: BTreeSet::new(),
        }
    }

    /// Record one epoch's flow sample and optionally transition state.
    /// Returns `true` if the breaker just tripped on this call (caller must emit
    /// `EmergencyProposal::FreezeMinting`).
    /// Idempotent: a second call with the same epoch number is a no-op (returns `false`).
    pub fn record_epoch(&mut self, sample: EpochFlowSample, current_reserve_ratio: f64) -> bool {
        if self.recorded_epochs.contains(&sample.epoch) {
            return false;
        }
        self.recorded_epochs.insert(sample.epoch);

        if !self.config.enabled {
            self.history.push_back(sample);
            return false;
        }

        let window = (self
            .config
            .consecutive_negative_epochs_to_trip
            .max(self.config.recovery_positive_epochs)) as usize;
        self.history.push_back(sample);
        while self.history.len() > window.max(1) {
            self.history.pop_front();
        }

        match self.state {
            TreasuryBreakerState::Closed => {
                let tripped = self.check_trip_conditions(current_reserve_ratio);
                if tripped {
                    let epoch = self.history.back().map(|s| s.epoch).unwrap_or(0);
                    self.state = TreasuryBreakerState::Open;
                    self.opened_at_epoch = Some(epoch);
                    return true;
                }
                false
            }
            TreasuryBreakerState::Open => {
                // Stay Open until recovery criteria met.
                let latest_positive = self
                    .history
                    .back()
                    .map(|s| s.net_units() >= 0)
                    .unwrap_or(false);
                if latest_positive {
                    self.state = TreasuryBreakerState::Recovering { positive_epochs: 1 };
                }
                false
            }
            TreasuryBreakerState::Recovering { positive_epochs } => {
                let latest_positive = self
                    .history
                    .back()
                    .map(|s| s.net_units() >= 0)
                    .unwrap_or(false);
                if !latest_positive {
                    // Reset recovery on negative epoch.
                    self.state = TreasuryBreakerState::Open;
                } else {
                    let new_count = positive_epochs + 1;
                    if new_count >= self.config.recovery_positive_epochs {
                        self.state = TreasuryBreakerState::Closed;
                        self.opened_at_epoch = None;
                    } else {
                        self.state = TreasuryBreakerState::Recovering {
                            positive_epochs: new_count,
                        };
                    }
                }
                false
            }
        }
    }

    pub fn state(&self) -> TreasuryBreakerState {
        self.state
    }
    pub fn is_tripped(&self) -> bool {
        self.state != TreasuryBreakerState::Closed
    }

    /// Governance override — forcibly close the breaker.
    pub fn force_close(&mut self) {
        self.state = TreasuryBreakerState::Closed;
        self.opened_at_epoch = None;
    }

    pub fn latest_sample(&self) -> Option<&EpochFlowSample> {
        self.history.back()
    }
    pub fn opened_at_epoch(&self) -> Option<u64> {
        self.opened_at_epoch
    }

    /// D7 — Scope-aware `record_epoch`. `MetaOnly` flow is a no-op: the
    /// free rail carries no UCR consideration, so it cannot be a sample
    /// in the treasury breaker. `Required` delegates to
    /// [`record_epoch`](Self::record_epoch).
    pub fn record_epoch_scoped(
        &mut self,
        sample: EpochFlowSample,
        current_reserve_ratio: f64,
        scope: EconomyScope,
    ) -> bool {
        match scope {
            EconomyScope::MetaOnly => false,
            EconomyScope::Required => self.record_epoch(sample, current_reserve_ratio),
        }
    }

    // ── internals ────────────────────────────────────────────────────────────

    fn check_trip_conditions(&self, current_reserve_ratio: f64) -> bool {
        // Condition 1: reserve ratio below floor.
        if current_reserve_ratio < self.config.trip_reserve_ratio_floor {
            return true;
        }
        // Condition 2: N consecutive negative-flow epochs.
        let n = self.config.consecutive_negative_epochs_to_trip as usize;
        if self.history.len() < n {
            return false;
        }
        self.history.iter().rev().take(n).all(|s| s.net_units() < 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> TreasuryBreakerConfig {
        TreasuryBreakerConfig::default() // consecutive=3, floor=1.02, recovery=7, enabled=true
    }

    fn sample(epoch: u64, net: i64) -> EpochFlowSample {
        if net >= 0 {
            EpochFlowSample {
                epoch,
                deposits_units: net as u64,
                borrow_fees_units: 0,
                settlement_fees_units: 0,
                redemptions_units: 0,
                subsidies_units: 0,
                payouts_units: 0,
            }
        } else {
            EpochFlowSample {
                epoch,
                deposits_units: 0,
                borrow_fees_units: 0,
                settlement_fees_units: 0,
                redemptions_units: (-net) as u64,
                subsidies_units: 0,
                payouts_units: 0,
            }
        }
    }

    fn healthy_ratio() -> f64 {
        1.5
    } // well above floor

    #[test]
    fn three_consecutive_negative_trips() {
        let mut b = TreasuryBreaker::new(config());
        assert!(!b.record_epoch(sample(0, -1), healthy_ratio()));
        assert!(!b.record_epoch(sample(1, -1), healthy_ratio()));
        // 3rd negative → trips
        assert!(b.record_epoch(sample(2, -1), healthy_ratio()));
        assert_eq!(b.state(), TreasuryBreakerState::Open);
    }

    #[test]
    fn two_negative_one_positive_no_trip() {
        let mut b = TreasuryBreaker::new(config());
        b.record_epoch(sample(0, -1), healthy_ratio());
        b.record_epoch(sample(1, -1), healthy_ratio());
        let tripped = b.record_epoch(sample(2, 100), healthy_ratio()); // positive breaks streak
        assert!(!tripped);
        assert_eq!(b.state(), TreasuryBreakerState::Closed);
    }

    #[test]
    fn two_negative_one_positive_two_negative_no_trip() {
        let mut b = TreasuryBreaker::new(config());
        b.record_epoch(sample(0, -1), healthy_ratio());
        b.record_epoch(sample(1, -1), healthy_ratio());
        b.record_epoch(sample(2, 1), healthy_ratio()); // positive
        b.record_epoch(sample(3, -1), healthy_ratio());
        let tripped = b.record_epoch(sample(4, -1), healthy_ratio()); // only 2 consecutive
        assert!(!tripped);
    }

    #[test]
    fn reserve_ratio_below_floor_trips_immediately() {
        let mut b = TreasuryBreaker::new(config());
        // Single epoch with ratio below floor=1.02
        let tripped = b.record_epoch(sample(0, 1000), 1.01);
        assert!(
            tripped,
            "ratio below floor must trip immediately regardless of flow"
        );
        assert_eq!(b.state(), TreasuryBreakerState::Open);
    }

    #[test]
    fn recovery_seven_positive_closes() {
        let mut b = TreasuryBreaker::new(config());
        // Trip it first
        for i in 0..3 {
            b.record_epoch(sample(i, -1), healthy_ratio());
        }
        assert_eq!(b.state(), TreasuryBreakerState::Open);
        // 7 positive epochs → recovery=7, should close
        for i in 3..10 {
            b.record_epoch(sample(i, 1), healthy_ratio());
        }
        assert_eq!(
            b.state(),
            TreasuryBreakerState::Closed,
            "7 positive epochs must close breaker"
        );
    }

    #[test]
    fn recovery_reset_on_negative() {
        let mut b = TreasuryBreaker::new(config());
        for i in 0..3 {
            b.record_epoch(sample(i, -1), healthy_ratio());
        }
        assert_eq!(b.state(), TreasuryBreakerState::Open);
        // 5 positive
        for i in 3..8 {
            b.record_epoch(sample(i, 1), healthy_ratio());
        }
        // should be Recovering { positive_epochs: 5 }
        assert!(matches!(b.state(), TreasuryBreakerState::Recovering { .. }));
        // 1 negative → resets
        b.record_epoch(sample(8, -1), healthy_ratio());
        assert_eq!(b.state(), TreasuryBreakerState::Open);
        // 2 more positive is NOT enough to close (need 7 consecutive again)
        b.record_epoch(sample(9, 1), healthy_ratio());
        b.record_epoch(sample(10, 1), healthy_ratio());
        assert!(b.is_tripped(), "still tripped after reset");
    }

    #[test]
    fn force_close_while_open() {
        let mut b = TreasuryBreaker::new(config());
        for i in 0..3 {
            b.record_epoch(sample(i, -1), healthy_ratio());
        }
        assert!(b.is_tripped());
        b.force_close();
        assert_eq!(b.state(), TreasuryBreakerState::Closed);
        assert!(!b.is_tripped());
    }

    #[test]
    fn disabled_never_trips() {
        let mut cfg = config();
        cfg.enabled = false;
        let mut b = TreasuryBreaker::new(cfg);
        for i in 0..10 {
            assert!(!b.record_epoch(sample(i, -1), 0.5)); // even ratio=0.5 below floor
        }
        assert_eq!(b.state(), TreasuryBreakerState::Closed);
    }

    #[test]
    fn latest_sample_reflects_last_epoch() {
        let mut b = TreasuryBreaker::new(config());
        b.record_epoch(sample(0, 100), healthy_ratio());
        b.record_epoch(sample(1, 200), healthy_ratio());
        assert_eq!(b.latest_sample().unwrap().epoch, 1);
    }

    #[test]
    fn net_units_positive_and_negative() {
        let pos = sample(0, 500);
        assert_eq!(pos.net_units(), 500);
        let neg = sample(0, -300);
        assert_eq!(neg.net_units(), -300);
    }

    #[test]
    fn record_epoch_idempotent_on_replay() {
        let mut b = TreasuryBreaker::new(config());
        // A positive-flow epoch — should never trip.
        let first = b.record_epoch(sample(1, 100), healthy_ratio());
        let second = b.record_epoch(sample(1, 100), healthy_ratio());
        // Neither call trips the breaker.
        assert!(!first);
        assert!(!second, "replay must be a no-op");
        // State after two calls equals state after one call.
        assert_eq!(b.state(), TreasuryBreakerState::Closed);
        // History must contain the sample exactly once.
        assert_eq!(b.latest_sample().unwrap().epoch, 1);
    }

    #[test]
    fn record_epoch_idempotent_does_not_double_trip() {
        let mut b = TreasuryBreaker::new(config());
        // Drive to the brink: two negative epochs (not yet tripped).
        b.record_epoch(sample(0, -1), healthy_ratio());
        b.record_epoch(sample(1, -1), healthy_ratio());
        // Third negative trips on first call.
        let first = b.record_epoch(sample(2, -1), healthy_ratio());
        assert!(first, "third consecutive negative must trip");
        assert_eq!(b.state(), TreasuryBreakerState::Open);
        // Replaying epoch 2 must not re-trip (breaker is already Open).
        let second = b.record_epoch(sample(2, -1), healthy_ratio());
        assert!(!second, "replay of a tripping epoch must be a no-op");
        assert_eq!(b.state(), TreasuryBreakerState::Open);
    }

    // ── D7: MetaOnly flow unaffected ─────────────────────────────────────

    #[test]
    fn d7_meta_only_samples_do_not_trip_breaker() {
        let mut b = TreasuryBreaker::new(config());
        // 5 consecutive "negative" samples routed as MetaOnly must be no-ops.
        for e in 0..5 {
            let tripped =
                b.record_epoch_scoped(sample(e, -1), healthy_ratio(), EconomyScope::MetaOnly);
            assert!(
                !tripped,
                "MetaOnly scope must never trip the treasury breaker"
            );
        }
        assert_eq!(b.state(), TreasuryBreakerState::Closed);
        // No history recorded for MetaOnly.
        assert!(b.latest_sample().is_none());
    }

    #[test]
    fn d7_required_samples_still_trip_breaker() {
        let mut b = TreasuryBreaker::new(config());
        b.record_epoch_scoped(sample(0, -1), healthy_ratio(), EconomyScope::Required);
        b.record_epoch_scoped(sample(1, -1), healthy_ratio(), EconomyScope::Required);
        let tripped = b.record_epoch_scoped(sample(2, -1), healthy_ratio(), EconomyScope::Required);
        assert!(tripped, "Required scope preserves the normal trip path");
        assert_eq!(b.state(), TreasuryBreakerState::Open);
    }
}
