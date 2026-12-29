//! Hybrid external epoch anchor with dead-man force-advance.
//!
//! Primary anchor: Bitcoin block height (fetched via configured RPC endpoint).
//! Fallback: dead-man force-advance when wall-seconds since last advance exceeds
//! `EpochAnchorConfig::max_wall_seconds_per_epoch` (default 14 400 s = 4 h).
//! Epoch counters never regress.

use thiserror::Error;
use urace_config::EpochAnchorConfig;

#[derive(Debug, Error, PartialEq)]
pub enum AnchorError {
    #[error("rpc failure: {0}")]
    RpcFailure(String),
    #[error("anchor regression: last={last}, current={current}")]
    Regression { last: u64, current: u64 },
    #[error("cross-source drift: primary={primary}, secondary={secondary}, tolerance={tolerance}")]
    CrossSourceDrift {
        primary: u64,
        secondary: u64,
        tolerance: u64,
    },
}

/// Source of epoch advancement signals.
pub trait AnchorSource {
    /// Current anchor value.
    /// For BitcoinBlockHeight: returns block height.
    /// For WallClock: returns wall-seconds since UNIX epoch.
    /// For QuorumTimestamp: returns median of signed peer timestamps.
    fn current(&self) -> Result<u64, AnchorError>;
}

/// Bitcoin block-height anchor. In production, fetches from an Esplora/Electrum endpoint.
/// When no endpoint is configured, always returns `AnchorError::RpcFailure`.
pub struct BitcoinBlockAnchor {
    /// Injected current block height — set by the caller (or a live RPC fetch).
    /// `None` means the endpoint is unavailable.
    pub current_height: Option<u64>,
}

impl BitcoinBlockAnchor {
    pub fn new(height: u64) -> Self {
        Self {
            current_height: Some(height),
        }
    }

    pub fn unavailable() -> Self {
        Self {
            current_height: None,
        }
    }

    /// Advance the internal height (simulates new Bitcoin blocks arriving).
    pub fn advance(&mut self, by: u64) {
        if let Some(h) = self.current_height.as_mut() {
            *h = h.saturating_add(by);
        }
    }
}

impl AnchorSource for BitcoinBlockAnchor {
    fn current(&self) -> Result<u64, AnchorError> {
        self.current_height
            .ok_or_else(|| AnchorError::RpcFailure("no btc_rpc_endpoint configured".into()))
    }
}

/// Wall-clock anchor using seconds since UNIX epoch.
/// In tests this is injected; in production it reads from the caller's clock.
pub struct WallClockAnchor {
    pub wall_secs: u64,
}

impl WallClockAnchor {
    pub fn new(secs: u64) -> Self {
        Self { wall_secs: secs }
    }
}

impl AnchorSource for WallClockAnchor {
    fn current(&self) -> Result<u64, AnchorError> {
        Ok(self.wall_secs)
    }
}

/// Dual-source anchor: primary A + secondary B, cross-validated for adversarial drift.
///
/// `current()` returns the primary's value only when the secondary's value projects
/// to the same anchor-unit range within `tolerance`. A disagreement beyond tolerance
/// returns `CrossSourceDrift`, so an RPC spoof of the primary cannot advance epochs
/// faster than the secondary clock allows.
///
/// `project` converts a secondary reading into the primary's unit so the two values
/// can be compared (e.g. wall-seconds → expected BTC block count).
pub struct DualAnchor<A: AnchorSource, B: AnchorSource> {
    pub primary: A,
    pub secondary: B,
    pub tolerance: u64,
    pub project: fn(u64) -> u64,
}

impl<A: AnchorSource, B: AnchorSource> DualAnchor<A, B> {
    pub fn new(primary: A, secondary: B, tolerance: u64, project: fn(u64) -> u64) -> Self {
        Self {
            primary,
            secondary,
            tolerance,
            project,
        }
    }
}

impl<A: AnchorSource, B: AnchorSource> AnchorSource for DualAnchor<A, B> {
    fn current(&self) -> Result<u64, AnchorError> {
        let p = self.primary.current()?;
        // Secondary RPC failure: trust primary alone (dead-man covers true silence).
        let Ok(s) = self.secondary.current() else {
            return Ok(p);
        };
        let projected = (self.project)(s);
        let diff = p.abs_diff(projected);
        if diff > self.tolerance {
            return Err(AnchorError::CrossSourceDrift {
                primary: p,
                secondary: projected,
                tolerance: self.tolerance,
            });
        }
        Ok(p)
    }
}

/// Reorg cooldown: dead-man force-advance is suppressed for this many epochs after a detected
/// Bitcoin block regression, preventing spurious epoch increments during chain reorgs.
const REORG_COOLDOWN_EPOCHS: u64 = 3;

/// Drives epoch advancement using a primary anchor source + a wall-time dead-man.
pub struct EpochAdvancer<A: AnchorSource> {
    pub source: A,
    config: EpochAnchorConfig,
    current_epoch: u64,
    /// Anchor value at the last epoch advance.
    anchor_at_last_advance: u64,
    /// Wall-seconds at the last epoch advance.
    wall_secs_at_last_advance: u64,
    /// Epoch at which the last Bitcoin block regression (reorg) was detected.
    /// Dead-man force-advance is suppressed while within REORG_COOLDOWN_EPOCHS of this value.
    last_reorg_epoch: u64,
}

impl<A: AnchorSource> EpochAdvancer<A> {
    pub fn new(
        source: A,
        config: EpochAnchorConfig,
        starting_epoch: u64,
        initial_anchor: u64,
        wall_secs: u64,
    ) -> Self {
        Self {
            source,
            config,
            current_epoch: starting_epoch,
            anchor_at_last_advance: initial_anchor,
            wall_secs_at_last_advance: wall_secs,
            last_reorg_epoch: 0,
        }
    }

    /// Call at high cadence (e.g. every 10 s) from the runtime loop.
    /// Returns `Some(new_epoch)` if the epoch advanced, `None` otherwise.
    pub fn maybe_advance(&mut self, now_wall_secs: u64) -> Option<u64> {
        if !self.config.enabled {
            return None;
        }

        let wall_elapsed = now_wall_secs.saturating_sub(self.wall_secs_at_last_advance);

        // Dead-man: force-advance regardless of anchor state, unless in reorg cooldown.
        let dead_man_elapsed = wall_elapsed >= self.config.max_wall_seconds_per_epoch;
        let in_reorg_cooldown =
            self.current_epoch.saturating_sub(self.last_reorg_epoch) < REORG_COOLDOWN_EPOCHS;
        let dead_man_fires = dead_man_elapsed && !in_reorg_cooldown;

        // Primary: anchor-based advance.
        let anchor_fires = match self.source.current() {
            Ok(current_anchor) => {
                if current_anchor < self.anchor_at_last_advance {
                    // Regression (chain reorg) — record epoch and do not advance.
                    // Caller can inspect via blocks_since_last_advance.
                    self.last_reorg_epoch = self.current_epoch;
                    false
                } else {
                    let blocks_elapsed = current_anchor - self.anchor_at_last_advance;
                    blocks_elapsed >= self.config.btc_blocks_per_epoch
                }
            }
            Err(_) => false, // RPC failure — fall back to dead-man
        };

        if anchor_fires || dead_man_fires {
            self.current_epoch = self.current_epoch.saturating_add(1);
            // Update anchor snapshot: use latest available value, or keep old on failure.
            if let Ok(new_anchor) = self.source.current() {
                self.anchor_at_last_advance = new_anchor;
            }
            self.wall_secs_at_last_advance = now_wall_secs;
            Some(self.current_epoch)
        } else {
            None
        }
    }

    pub fn current_epoch(&self) -> u64 {
        self.current_epoch
    }

    pub fn seconds_since_last_advance(&self, now_wall_secs: u64) -> u64 {
        now_wall_secs.saturating_sub(self.wall_secs_at_last_advance)
    }

    pub fn blocks_since_last_advance(&self) -> Result<u64, AnchorError> {
        let current = self.source.current()?;
        if current < self.anchor_at_last_advance {
            return Err(AnchorError::Regression {
                last: self.anchor_at_last_advance,
                current,
            });
        }
        Ok(current - self.anchor_at_last_advance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn btc_advancer(start_height: u64, epoch: u64, wall: u64) -> EpochAdvancer<BitcoinBlockAnchor> {
        EpochAdvancer::new(
            BitcoinBlockAnchor::new(start_height),
            EpochAnchorConfig::default(),
            epoch,
            start_height,
            wall,
        )
    }

    fn wall_advancer(start_secs: u64, epoch: u64) -> EpochAdvancer<WallClockAnchor> {
        let mut config = EpochAnchorConfig::default();
        // For WallClock source: use seconds as the anchor unit.
        // Both thresholds are set to 3600 so the anchor and dead-man fire together at 1h.
        config.max_wall_seconds_per_epoch = 3600; // 1h wall clock epoch
        config.btc_blocks_per_epoch = 3600; // 3600 anchor units = 1h of wall seconds
        EpochAdvancer::new(
            WallClockAnchor::new(start_secs),
            config,
            epoch,
            start_secs,
            start_secs,
        )
    }

    #[test]
    fn btc_source_advances_by_6_blocks_advances_epoch() {
        // default: btc_blocks_per_epoch = 6, max_wall = 14_400
        let mut adv = btc_advancer(1000, 5, 0);
        adv.source.advance(6);
        let result = adv.maybe_advance(100); // only 100s elapsed — no dead-man
        assert_eq!(result, Some(6));
        assert_eq!(adv.current_epoch(), 6);
    }

    #[test]
    fn btc_source_5_blocks_no_advance() {
        let mut adv = btc_advancer(1000, 5, 0);
        adv.source.advance(5); // one short
        let result = adv.maybe_advance(100);
        assert!(result.is_none());
        assert_eq!(adv.current_epoch(), 5);
    }

    #[test]
    fn dead_man_fires_after_wall_timeout() {
        // BTC source advances only 5 blocks, but wall time exceeds max.
        let mut adv = btc_advancer(1000, 5, 0);
        adv.source.advance(5); // not enough for anchor
        let result = adv.maybe_advance(14_400); // exactly at dead-man threshold
        assert_eq!(result, Some(6));
    }

    #[test]
    fn btc_regression_no_advance() {
        let mut adv = btc_advancer(1000, 5, 0);
        // Simulate a reorg: current height < last advance anchor
        adv.source.current_height = Some(999); // below anchor_at_last_advance (1000)
        let result = adv.maybe_advance(100);
        assert!(result.is_none(), "regression must not advance epoch");
        assert_eq!(adv.current_epoch(), 5);
    }

    #[test]
    fn btc_regression_then_dead_man() {
        // With the reorg cooldown, a regression recorded at epoch 5 sets last_reorg_epoch=5.
        // current_epoch(5) - last_reorg_epoch(5) = 0 < 3, so dead-man is suppressed.
        let mut adv = btc_advancer(1000, 5, 0);
        adv.source.current_height = Some(999); // regression
        let result = adv.maybe_advance(14_400); // dead-man would fire but cooldown suppresses it
        assert!(
            result.is_none(),
            "dead-man must be suppressed during reorg cooldown"
        );
    }

    #[test]
    fn dead_man_suppressed_during_reorg_cooldown() {
        // Start at epoch 10. Trigger a reorg to record last_reorg_epoch = 10.
        let mut adv = btc_advancer(1000, 10, 0);
        adv.source.current_height = Some(999); // below anchor — reorg detected
        let r1 = adv.maybe_advance(14_400); // dead-man elapsed but cooldown active (10-10=0 < 3)
        assert!(
            r1.is_none(),
            "force-advance must be suppressed immediately after reorg"
        );
        assert_eq!(
            adv.current_epoch(),
            10,
            "epoch must not change during cooldown"
        );

        // Advance 2 more epochs via Bitcoin blocks (still within 3-epoch cooldown window).
        adv.source.current_height = Some(1006); // 6 blocks above original anchor
        let r2 = adv.maybe_advance(14_401); // anchor fires — epoch 11
        assert_eq!(r2, Some(11));
        adv.source.advance(6); // source now at 1012
        let r3 = adv.maybe_advance(28_802); // anchor fires — epoch 12
        assert_eq!(r3, Some(12));

        // Dead-man elapsed, but current_epoch=12, last_reorg_epoch=10: 12-10=2 < 3 — cooldown active.
        // Keep anchor healthy (no regression) so only dead-man is tested.
        adv.source.advance(0); // source stays at 1012; 1012 - 1012 = 0 < 6, anchor won't fire
        let r4 = adv.maybe_advance(43_203); // dead-man elapsed; suppressed (12-10=2 < 3)
        assert!(
            r4.is_none(),
            "dead-man must remain suppressed within 3-epoch cooldown window"
        );

        // Advance one more epoch via anchor to reach current_epoch=13 (13-10=3 >= 3 → cooldown over).
        adv.source.advance(6); // source now 1018; 1018-1012=6 >= 6
        let r5 = adv.maybe_advance(43_204); // anchor fires — epoch 13
        assert_eq!(r5, Some(13));

        // Dead-man can now fire: current_epoch=13, last_reorg_epoch=10: 13-10=3 >= 3.
        // Keep anchor inactive (no regression, but not enough blocks) to isolate dead-man.
        adv.source.advance(0); // source stays at 1018; already updated anchor_at_last_advance=1018; 0 new blocks
        let r6 = adv.maybe_advance(57_605); // 57_605 - 43_204 = 14_401 >= 14_400 — dead-man fires
        assert_eq!(
            r6,
            Some(14),
            "dead-man must fire once reorg cooldown has expired"
        );
    }

    #[test]
    fn rpc_failure_dead_man_advances() {
        let source = BitcoinBlockAnchor::unavailable();
        let config = EpochAnchorConfig::default();
        let mut adv = EpochAdvancer::new(source, config, 5, 1000, 0);
        // RPC fails → no anchor advance; but dead-man fires at 14_400s
        let result = adv.maybe_advance(14_400);
        assert_eq!(result, Some(6));
    }

    #[test]
    fn rpc_failure_before_dead_man_no_advance() {
        let source = BitcoinBlockAnchor::unavailable();
        let config = EpochAnchorConfig::default();
        let mut adv = EpochAdvancer::new(source, config, 5, 1000, 0);
        let result = adv.maybe_advance(100); // only 100s — no dead-man yet
        assert!(result.is_none());
    }

    #[test]
    fn wall_clock_anchor_advances_epoch_at_1h() {
        let mut adv = wall_advancer(0, 10);
        adv.source.wall_secs = 3600;
        let result = adv.maybe_advance(3600);
        assert_eq!(result, Some(11));
    }

    #[test]
    fn wall_clock_anchor_no_advance_before_1h() {
        let mut adv = wall_advancer(0, 10);
        adv.source.wall_secs = 3599;
        let result = adv.maybe_advance(3599);
        assert!(result.is_none());
    }

    #[test]
    fn multiple_epoch_advances_accumulate() {
        let mut adv = btc_advancer(1000, 0, 0);
        adv.source.advance(6);
        assert_eq!(adv.maybe_advance(100), Some(1));
        adv.source.advance(6);
        assert_eq!(adv.maybe_advance(200), Some(2));
        adv.source.advance(6);
        assert_eq!(adv.maybe_advance(300), Some(3));
        assert_eq!(adv.current_epoch(), 3);
    }

    #[test]
    fn seconds_since_last_advance_correct() {
        let adv = btc_advancer(1000, 5, 100);
        assert_eq!(adv.seconds_since_last_advance(500), 400);
    }

    #[test]
    fn blocks_since_last_advance_correct() {
        let mut adv = btc_advancer(1000, 5, 0);
        adv.source.advance(3);
        assert_eq!(adv.blocks_since_last_advance().unwrap(), 3);
    }

    #[test]
    fn blocks_since_last_advance_regression_error() {
        let mut adv = btc_advancer(1000, 5, 0);
        adv.source.current_height = Some(998);
        assert!(adv.blocks_since_last_advance().is_err());
    }

    // BTC mean block time ≈ 600 s. Secondary wall-seconds → expected blocks.
    fn btc_blocks_from_secs(secs: u64) -> u64 {
        secs / 600
    }

    #[test]
    fn dual_anchor_agrees_returns_primary() {
        let dual = DualAnchor::new(
            BitcoinBlockAnchor::new(1000),
            WallClockAnchor::new(600_000), // projects to 1000 blocks
            2,                             // 2 blocks tolerance
            btc_blocks_from_secs,
        );
        assert_eq!(dual.current().unwrap(), 1000);
    }

    #[test]
    fn dual_anchor_drift_errors() {
        let dual = DualAnchor::new(
            BitcoinBlockAnchor::new(2000), // primary claims 2000 blocks
            WallClockAnchor::new(600_000), // secondary projects to 1000
            2,
            btc_blocks_from_secs,
        );
        assert!(matches!(
            dual.current(),
            Err(AnchorError::CrossSourceDrift { .. })
        ));
    }

    #[test]
    fn dual_anchor_secondary_rpc_fail_trusts_primary() {
        let dual = DualAnchor::new(
            BitcoinBlockAnchor::new(1000),
            BitcoinBlockAnchor::unavailable(),
            2,
            |x| x,
        );
        assert_eq!(dual.current().unwrap(), 1000);
    }

    #[test]
    fn dual_anchor_primary_rpc_fail_propagates() {
        let dual = DualAnchor::new(
            BitcoinBlockAnchor::unavailable(),
            WallClockAnchor::new(600_000),
            2,
            btc_blocks_from_secs,
        );
        assert!(matches!(dual.current(), Err(AnchorError::RpcFailure(_))));
    }

    #[test]
    fn disabled_anchor_never_advances() {
        let mut config = EpochAnchorConfig::default();
        config.enabled = false;
        let mut adv = EpochAdvancer::new(BitcoinBlockAnchor::new(1000), config, 5, 1000, 0);
        adv.source.advance(100);
        assert!(adv.maybe_advance(99_999).is_none());
        assert_eq!(adv.current_epoch(), 5);
    }
}
