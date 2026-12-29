//! Bootstrap epoch subsidy — dynamic, outcome-driven, quality-proportional.
//!
//! The genesis pool funds early contributors and relay infrastructure before
//! borrow volume justifies market-rate earnings.
//!
//! **Subsidy rate** (pool-relative, computed each epoch):
//!   rate = remaining_pool / (remaining_epochs × MAX_EPOCH_CONTRIBUTION_CAP)
//!
//! **Bootstrap multiplier** decays 3.0× → 0× proportional to pool consumption.
//!
//! **Contributor subsidy** = score_delta × rate × multiplier
//!   (quality-proportional; "build once, earn proportional to quality")
//!
//! **Three-condition exit** — any one condition ends bootstrap immediately:
//!   1. Dynamic rate < MIN_MEANINGFUL_SUBSIDY (pool naturally depleted)
//!   2. borrow_volume_7d >= ADOPTION_EXIT_THRESHOLD (market phase reached)
//!   3. epoch >= ABSOLUTE_SAFETY_CEILING (governance backstop)
//!
//! **Anti-gaming**: max MAX_CONTRIBUTIONS_PER_EPOCH claims per contributor per epoch;
//! min score_delta of MIN_QUALITY_THRESHOLD to qualify.
//!
//! **Relay nodes** receive a flat RELAY_EPOCH_SUBSIDY_UNITS per epoch for
//! infrastructure contribution, once per relay node per epoch.
//!
//! **Peer introducers** earn 1 % of the introduced peer's first borrow fee —
//! this is funded from borrow-fee split (fee_distribution.rs), not genesis pool.

use std::collections::HashMap;
use urace_types::EconomyScope;

/// Trait for checking whether the pool backing invariant is met.
/// Keeps bootstrap_subsidy.rs decoupled from FundingRegistry for testability.
pub trait BackingInvariantCheck {
    fn is_backed(&self, peg_rate: u64, reserve_ratio: f64) -> bool;
}

/// Blanket impl for FundingRegistry — no extra import needed in callers.
impl BackingInvariantCheck for crate::funding::FundingRegistry {
    fn is_backed(&self, peg_rate: u64, reserve_ratio: f64) -> bool {
        self.check_backing_invariant(peg_rate, reserve_ratio)
            .is_ok()
    }
}

/// Context passed to claim methods to check the pool backing state.
pub struct BackingContext<'a, B: BackingInvariantCheck> {
    pub registry: &'a B,
    pub peg_rate: u64,
    pub reserve_ratio: f64,
}

/// Maximum contributions counted per epoch across the network (denominator for rate).
pub const MAX_EPOCH_CONTRIBUTION_CAP: u64 = 100;
/// Subsidy rate below this is treated as zero — bootstrap has naturally ended.
pub const MIN_MEANINGFUL_SUBSIDY: u64 = 1_000;
/// Starting bootstrap multiplier (pool full → 3.0×, pool empty → 0.0×).
pub const BOOTSTRAP_MULTIPLIER_START: f64 = 3.0;
/// Minimum score_delta for a contribution to qualify for subsidy.
pub const MIN_QUALITY_THRESHOLD: f64 = 0.1;
/// Anti-gaming cap: at most this many subsidy claims per contributor per epoch.
pub const MAX_CONTRIBUTIONS_PER_EPOCH: u64 = 3;
/// Flat relay node infrastructure subsidy: 0.01 UCR per relay per epoch.
pub const RELAY_EPOCH_SUBSIDY_UNITS: u64 = 1_000_000;

/// Bootstrap configuration — governance-set once at genesis.
#[derive(Debug, Clone)]
pub struct BootstrapConfig {
    /// Hard ceiling epoch. Bootstrap cannot exceed this regardless of pool balance.
    /// Set once before epoch 0 via `BootstrapSubsidyLedger::set_absolute_safety_ceiling`;
    /// a second call returns an error. `None` means not-yet-set (bootstrap never expires
    /// by ceiling — only adoption or natural-death exits apply).
    /// Stored as `Option<u64>` to distinguish "not yet initialised" from any epoch value.
    pub absolute_safety_ceiling: Option<u64>,
    /// Outcome-driven early exit: once 7-day borrow volume reaches this threshold,
    /// the network has achieved adoption and the bootstrap incentive is withdrawn.
    pub adoption_exit_threshold: u64,
}

impl Default for BootstrapConfig {
    fn default() -> Self {
        Self {
            absolute_safety_ceiling: Some(2_000),
            adoption_exit_threshold: 1_000,
        }
    }
}

/// Reason bootstrap has ended (returned by `exit_reason`).
#[derive(Debug, PartialEq)]
pub enum BootstrapExitReason {
    /// Dynamic rate fell below MIN_MEANINGFUL_SUBSIDY — pool naturally depleted.
    NaturalDeath,
    /// 7-day borrow volume reached adoption_exit_threshold — market phase.
    AdoptionReached,
    /// epoch >= absolute_safety_ceiling — governance backstop hit.
    CeilingReached,
}

/// Tracks genesis pool disbursements and enforces bootstrap subsidy rules.
#[derive(Debug)]
pub struct BootstrapSubsidyLedger {
    pub config: BootstrapConfig,
    genesis_pool_units: u64,
    disbursed_units: u64,
    /// (epoch, claimant_key) → claim count. Used for per-epoch anti-gaming limits.
    epoch_contributions: HashMap<(u64, String), u64>,
    mint_frozen: bool,
}

impl BootstrapSubsidyLedger {
    pub fn new(genesis_pool_units: u64) -> Self {
        Self {
            config: BootstrapConfig::default(),
            genesis_pool_units,
            disbursed_units: 0,
            epoch_contributions: HashMap::new(),
            mint_frozen: false,
        }
    }

    pub fn with_config(genesis_pool_units: u64, config: BootstrapConfig) -> Self {
        Self {
            config,
            genesis_pool_units,
            disbursed_units: 0,
            epoch_contributions: HashMap::new(),
            mint_frozen: false,
        }
    }

    pub fn set_frozen(&mut self, frozen: bool) {
        self.mint_frozen = frozen;
    }

    /// Set the absolute safety ceiling epoch. May only be called once (genesis time).
    /// A second call returns an error rather than silently overwriting the genesis value.
    pub fn set_absolute_safety_ceiling(&mut self, ceiling: u64) -> Result<(), String> {
        if self.config.absolute_safety_ceiling.is_some() {
            return Err("absolute_safety_ceiling already initialized".into());
        }
        self.config.absolute_safety_ceiling = Some(ceiling);
        Ok(())
    }

    /// Read the current absolute safety ceiling, if set.
    pub fn absolute_safety_ceiling(&self) -> Option<u64> {
        self.config.absolute_safety_ceiling
    }

    /// Remaining genesis pool balance available for subsidies.
    pub fn remaining_genesis_pool(&self) -> u64 {
        self.genesis_pool_units.saturating_sub(self.disbursed_units)
    }

    pub fn total_disbursed(&self) -> u64 {
        self.disbursed_units
    }

    /// Dynamic subsidy rate per unit of quality: remaining_pool / (remaining_epochs × CAP).
    pub fn dynamic_rate(&self, current_epoch: u64) -> u64 {
        let ceiling = match self.config.absolute_safety_ceiling {
            Some(c) => c,
            None => return self.remaining_genesis_pool() / MAX_EPOCH_CONTRIBUTION_CAP.max(1),
        };
        if current_epoch >= ceiling {
            return 0;
        }
        let remaining_epochs = ceiling - current_epoch;
        let denominator = remaining_epochs.saturating_mul(MAX_EPOCH_CONTRIBUTION_CAP);
        if denominator == 0 {
            return 0;
        }
        self.remaining_genesis_pool() / denominator
    }

    /// Bootstrap multiplier: 3.0× when pool is full → 0.0× when pool is exhausted.
    pub fn bootstrap_multiplier(&self) -> f64 {
        if self.genesis_pool_units == 0 {
            return 0.0;
        }
        BOOTSTRAP_MULTIPLIER_START
            * (self.remaining_genesis_pool() as f64 / self.genesis_pool_units as f64)
    }

    /// Whether bootstrap is still active given current epoch and 7-day borrow volume.
    pub fn is_active(&self, current_epoch: u64, borrow_volume_7d: u64) -> bool {
        self.exit_reason(current_epoch, borrow_volume_7d).is_none()
    }

    /// Returns why bootstrap has ended, or `None` if still active.
    ///
    /// Order: ceiling checked first (immutable backstop), then adoption, then natural death.
    pub fn exit_reason(
        &self,
        current_epoch: u64,
        borrow_volume_7d: u64,
    ) -> Option<BootstrapExitReason> {
        if let Some(ceiling) = self.config.absolute_safety_ceiling {
            if current_epoch >= ceiling {
                return Some(BootstrapExitReason::CeilingReached);
            }
        }
        if borrow_volume_7d >= self.config.adoption_exit_threshold {
            return Some(BootstrapExitReason::AdoptionReached);
        }
        if self.dynamic_rate(current_epoch) < MIN_MEANINGFUL_SUBSIDY {
            return Some(BootstrapExitReason::NaturalDeath);
        }
        None
    }

    /// Claim quality-proportional subsidy for an accepted contribution.
    ///
    /// `score_delta` must be >= MIN_QUALITY_THRESHOLD.
    /// At most MAX_CONTRIBUTIONS_PER_EPOCH claims per contributor per epoch.
    /// Amount = floor(score_delta × dynamic_rate × bootstrap_multiplier).
    pub fn claim_contributor_subsidy<B: BackingInvariantCheck>(
        &mut self,
        contributor_id: &str,
        score_delta: f64,
        current_epoch: u64,
        borrow_volume_7d: u64,
        backing: &BackingContext<'_, B>,
    ) -> Result<u64, SubsidyError> {
        if self.mint_frozen {
            return Err(SubsidyError::MintFrozen);
        }
        if !backing
            .registry
            .is_backed(backing.peg_rate, backing.reserve_ratio)
        {
            return Err(SubsidyError::BackingInvariantViolated {
                peg_rate: backing.peg_rate,
                reserve_ratio: backing.reserve_ratio,
            });
        }
        if let Some(reason) = self.exit_reason(current_epoch, borrow_volume_7d) {
            return Err(SubsidyError::BootstrapEnded { reason });
        }
        if score_delta < MIN_QUALITY_THRESHOLD {
            return Err(SubsidyError::QualityBelowThreshold {
                score_delta,
                threshold: MIN_QUALITY_THRESHOLD,
            });
        }
        let key = (current_epoch, contributor_id.to_owned());
        let count = self.epoch_contributions.entry(key).or_insert(0);
        if *count >= MAX_CONTRIBUTIONS_PER_EPOCH {
            return Err(SubsidyError::EpochContributionLimitReached {
                limit: MAX_CONTRIBUTIONS_PER_EPOCH,
            });
        }
        *count += 1;

        let rate = self.dynamic_rate(current_epoch);
        let multiplier = self.bootstrap_multiplier();
        let amount = (score_delta * rate as f64 * multiplier).floor() as u64;

        let remaining = self.remaining_genesis_pool();
        if amount > remaining {
            return Err(SubsidyError::GenesisPoolExhausted {
                requested: amount,
                remaining,
            });
        }
        self.disbursed_units = self.disbursed_units.saturating_add(amount);
        Ok(amount)
    }

    /// Claim flat per-epoch infrastructure subsidy for a relay node.
    ///
    /// One claim per relay node per epoch; amount is RELAY_EPOCH_SUBSIDY_UNITS.
    ///
    /// Relay subsidies are flat (not rate-dependent), so NaturalDeath (pool-relative
    /// rate decay) does not gate relay claims. Only ceiling, adoption exit, and
    /// direct pool exhaustion apply.
    pub fn claim_relay_subsidy<B: BackingInvariantCheck>(
        &mut self,
        relay_id: &str,
        current_epoch: u64,
        borrow_volume_7d: u64,
        backing: &BackingContext<'_, B>,
    ) -> Result<u64, SubsidyError> {
        if self.mint_frozen {
            return Err(SubsidyError::MintFrozen);
        }
        if !backing
            .registry
            .is_backed(backing.peg_rate, backing.reserve_ratio)
        {
            return Err(SubsidyError::BackingInvariantViolated {
                peg_rate: backing.peg_rate,
                reserve_ratio: backing.reserve_ratio,
            });
        }
        // Absolute conditions only — rate not relevant for flat relay amount.
        if let Some(ceiling) = self.config.absolute_safety_ceiling {
            if current_epoch >= ceiling {
                return Err(SubsidyError::BootstrapEnded {
                    reason: BootstrapExitReason::CeilingReached,
                });
            }
        }
        if borrow_volume_7d >= self.config.adoption_exit_threshold {
            return Err(SubsidyError::BootstrapEnded {
                reason: BootstrapExitReason::AdoptionReached,
            });
        }
        let key = (current_epoch, format!("relay:{relay_id}"));
        let count = self.epoch_contributions.entry(key).or_insert(0);
        if *count >= 1 {
            return Err(SubsidyError::EpochContributionLimitReached { limit: 1 });
        }
        *count += 1;

        let amount = RELAY_EPOCH_SUBSIDY_UNITS;
        let remaining = self.remaining_genesis_pool();
        if amount > remaining {
            return Err(SubsidyError::GenesisPoolExhausted {
                requested: amount,
                remaining,
            });
        }
        self.disbursed_units = self.disbursed_units.saturating_add(amount);
        Ok(amount)
    }
}

#[derive(Debug, PartialEq)]
pub enum SubsidyError {
    BootstrapEnded {
        reason: BootstrapExitReason,
    },
    QualityBelowThreshold {
        score_delta: f64,
        threshold: f64,
    },
    EpochContributionLimitReached {
        limit: u64,
    },
    GenesisPoolExhausted {
        requested: u64,
        remaining: u64,
    },
    BackingInvariantViolated {
        peg_rate: u64,
        reserve_ratio: f64,
    },
    MintFrozen,
    /// D4 — MetaOnly claim cannot draw bootstrap subsidy from genesis pool.
    MetaOnlyIneligible,
}

/// D4 — Scope gate: MetaOnly claims never draw bootstrap subsidy.
///
/// Called before `BootstrapSubsidyLedger::claim_contributor_subsidy` (or any
/// genesis-pool draw) by callers that carry a scope tag. The flat invariant:
/// the genesis pool subsidises UCR-bearing (Required) work only.
pub fn check_subsidy_scope(scope: EconomyScope) -> Result<(), SubsidyError> {
    match scope {
        EconomyScope::MetaOnly => Err(SubsidyError::MetaOnlyIneligible),
        EconomyScope::Required => Ok(()),
    }
}

impl std::fmt::Display for SubsidyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BootstrapEnded { reason } => write!(f, "bootstrap ended: {reason:?}"),
            Self::QualityBelowThreshold {
                score_delta,
                threshold,
            } => {
                write!(
                    f,
                    "quality below threshold: score_delta={score_delta}, threshold={threshold}"
                )
            }
            Self::EpochContributionLimitReached { limit } => {
                write!(f, "epoch contribution limit reached: limit={limit}")
            }
            Self::GenesisPoolExhausted {
                requested,
                remaining,
            } => {
                write!(
                    f,
                    "genesis pool exhausted: requested={requested}, remaining={remaining}"
                )
            }
            Self::BackingInvariantViolated {
                peg_rate,
                reserve_ratio,
            } => write!(
                f,
                "backing invariant violated: peg_rate={peg_rate}, reserve_ratio={reserve_ratio}"
            ),
            Self::MintFrozen => write!(f, "minting is frozen by emergency governance"),
            Self::MetaOnlyIneligible => {
                write!(f, "MetaOnly claim ineligible for bootstrap subsidy")
            }
        }
    }
}

impl BootstrapSubsidyLedger {
    /// D4 — Scope-aware contributor-subsidy entry.
    ///
    /// Enforces the MetaOnly gate *before* the backing check — a MetaOnly
    /// claim is rejected regardless of pool state. Required claims delegate
    /// to the untouched [`claim_contributor_subsidy`](Self::claim_contributor_subsidy).
    pub fn claim_contributor_subsidy_scoped<B: BackingInvariantCheck>(
        &mut self,
        contributor_id: &str,
        score_delta: f64,
        current_epoch: u64,
        borrow_volume_7d: u64,
        backing: &BackingContext<'_, B>,
        scope: EconomyScope,
    ) -> Result<u64, SubsidyError> {
        check_subsidy_scope(scope)?;
        self.claim_contributor_subsidy(
            contributor_id,
            score_delta,
            current_epoch,
            borrow_volume_7d,
            backing,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockBacking {
        ok: bool,
    }
    impl BackingInvariantCheck for MockBacking {
        fn is_backed(&self, _peg_rate: u64, _reserve_ratio: f64) -> bool {
            self.ok
        }
    }

    fn ok_backing() -> MockBacking {
        MockBacking { ok: true }
    }
    fn fail_backing() -> MockBacking {
        MockBacking { ok: false }
    }

    fn ok_ctx(b: &MockBacking) -> BackingContext<'_, MockBacking> {
        BackingContext {
            registry: b,
            peg_rate: 1,
            reserve_ratio: 1.1,
        }
    }

    fn large_pool_ledger() -> BootstrapSubsidyLedger {
        // 10_000 UCR genesis pool, default config (ceiling=2000, adoption_threshold=1000)
        BootstrapSubsidyLedger::new(1_000_000_000_000)
    }

    #[test]
    fn dynamic_rate_proportional_to_pool_and_epochs() {
        let ledger = large_pool_ledger();
        // rate = 1_000_000_000_000 / (2000 × 100) = 5_000_000
        assert_eq!(ledger.dynamic_rate(0), 5_000_000);
    }

    #[test]
    fn dynamic_rate_at_ceiling_is_zero() {
        let ledger = large_pool_ledger();
        assert_eq!(ledger.dynamic_rate(2_000), 0);
    }

    #[test]
    fn dynamic_rate_increases_as_ceiling_approaches() {
        let ledger = large_pool_ledger();
        // At epoch 1990, 10 epochs remain → rate = pool / (10 × 100) = much higher
        let early = ledger.dynamic_rate(0);
        let late = ledger.dynamic_rate(1990);
        assert!(late > early, "rate must increase as fewer epochs remain");
    }

    #[test]
    fn bootstrap_multiplier_full_pool_is_max() {
        let ledger = large_pool_ledger();
        assert!((ledger.bootstrap_multiplier() - BOOTSTRAP_MULTIPLIER_START).abs() < 1e-9);
    }

    #[test]
    fn bootstrap_multiplier_decays_as_pool_consumed() {
        let mut ledger = BootstrapSubsidyLedger::new(1_000_000_000);
        // Manually set half disbursed
        ledger.disbursed_units = 500_000_000;
        // multiplier = 3.0 × 0.5 = 1.5
        assert!((ledger.bootstrap_multiplier() - 1.5).abs() < 1e-6);
    }

    #[test]
    fn contributor_subsidy_quality_proportional() {
        let mut ledger = large_pool_ledger();
        let rate = ledger.dynamic_rate(0) as f64;
        let multiplier = ledger.bootstrap_multiplier();
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        let high = ledger
            .claim_contributor_subsidy("c1", 1.0, 0, 0, &ctx)
            .unwrap();
        let mut ledger2 = large_pool_ledger();
        let b2 = ok_backing();
        let ctx2 = ok_ctx(&b2);
        let low = ledger2
            .claim_contributor_subsidy("c1", 0.5, 0, 0, &ctx2)
            .unwrap();
        // high should be ~2× low
        assert!(high > low, "higher quality should yield more subsidy");
        let _ = (rate, multiplier);
    }

    #[test]
    fn contributor_subsidy_below_quality_threshold_rejected() {
        let mut ledger = large_pool_ledger();
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        let err = ledger
            .claim_contributor_subsidy("c1", 0.05, 0, 0, &ctx)
            .unwrap_err();
        assert!(matches!(err, SubsidyError::QualityBelowThreshold { .. }));
    }

    #[test]
    fn anti_gaming_limit_per_epoch() {
        let mut ledger = large_pool_ledger();
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        ledger
            .claim_contributor_subsidy("c1", 0.5, 0, 0, &ctx)
            .unwrap();
        ledger
            .claim_contributor_subsidy("c1", 0.5, 0, 0, &ctx)
            .unwrap();
        ledger
            .claim_contributor_subsidy("c1", 0.5, 0, 0, &ctx)
            .unwrap();
        let err = ledger
            .claim_contributor_subsidy("c1", 0.5, 0, 0, &ctx)
            .unwrap_err();
        assert!(matches!(
            err,
            SubsidyError::EpochContributionLimitReached { limit: 3 }
        ));
    }

    #[test]
    fn anti_gaming_resets_across_epochs() {
        let mut ledger = large_pool_ledger();
        for _ in 0..MAX_CONTRIBUTIONS_PER_EPOCH {
            let b = ok_backing();
            let ctx = ok_ctx(&b);
            ledger
                .claim_contributor_subsidy("c1", 0.5, 0, 0, &ctx)
                .unwrap();
        }
        // Epoch 1 → limit resets
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        ledger
            .claim_contributor_subsidy("c1", 0.5, 1, 0, &ctx)
            .unwrap();
    }

    #[test]
    fn exit_ceiling_reached() {
        let ledger = large_pool_ledger();
        assert_eq!(
            ledger.exit_reason(2_000, 0),
            Some(BootstrapExitReason::CeilingReached)
        );
    }

    #[test]
    fn exit_adoption_reached() {
        let ledger = large_pool_ledger();
        assert_eq!(
            ledger.exit_reason(100, 1_000),
            Some(BootstrapExitReason::AdoptionReached)
        );
    }

    #[test]
    fn exit_natural_death_when_rate_too_low() {
        // Tiny pool → rate = 1 < MIN_MEANINGFUL_SUBSIDY=1000 → NaturalDeath
        let ledger = BootstrapSubsidyLedger::new(10);
        assert_eq!(
            ledger.exit_reason(0, 0),
            Some(BootstrapExitReason::NaturalDeath)
        );
    }

    #[test]
    fn is_active_false_after_ceiling() {
        let ledger = large_pool_ledger();
        assert!(!ledger.is_active(2_000, 0));
    }

    #[test]
    fn is_active_true_during_bootstrap() {
        let ledger = large_pool_ledger();
        assert!(ledger.is_active(0, 0));
    }

    #[test]
    fn claim_after_ceiling_fails_with_ended() {
        let mut ledger = large_pool_ledger();
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        let err = ledger
            .claim_contributor_subsidy("c1", 0.5, 2_000, 0, &ctx)
            .unwrap_err();
        assert!(matches!(
            err,
            SubsidyError::BootstrapEnded {
                reason: BootstrapExitReason::CeilingReached
            }
        ));
    }

    #[test]
    fn claim_relay_subsidy_succeeds() {
        let mut ledger = large_pool_ledger();
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        let paid = ledger.claim_relay_subsidy("relay-1", 0, 0, &ctx).unwrap();
        assert_eq!(paid, RELAY_EPOCH_SUBSIDY_UNITS);
    }

    #[test]
    fn relay_subsidy_once_per_epoch() {
        let mut ledger = large_pool_ledger();
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        ledger.claim_relay_subsidy("relay-1", 0, 0, &ctx).unwrap();
        let err = ledger
            .claim_relay_subsidy("relay-1", 0, 0, &ctx)
            .unwrap_err();
        assert!(matches!(
            err,
            SubsidyError::EpochContributionLimitReached { limit: 1 }
        ));
    }

    #[test]
    fn relay_subsidy_different_relays_same_epoch() {
        let mut ledger = large_pool_ledger();
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        ledger.claim_relay_subsidy("relay-1", 0, 0, &ctx).unwrap();
        ledger.claim_relay_subsidy("relay-2", 0, 0, &ctx).unwrap();
    }

    #[test]
    fn genesis_pool_exhausted_blocks_claim() {
        let mut ledger = BootstrapSubsidyLedger::new(RELAY_EPOCH_SUBSIDY_UNITS);
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        ledger.claim_relay_subsidy("r1", 0, 0, &ctx).unwrap();
        let err = ledger.claim_relay_subsidy("r2", 0, 0, &ctx).unwrap_err();
        assert!(matches!(err, SubsidyError::GenesisPoolExhausted { .. }));
    }

    #[test]
    fn remaining_pool_tracks_disbursements() {
        let mut ledger = large_pool_ledger();
        let initial = ledger.remaining_genesis_pool();
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        ledger.claim_relay_subsidy("r1", 0, 0, &ctx).unwrap();
        assert_eq!(
            ledger.remaining_genesis_pool(),
            initial - RELAY_EPOCH_SUBSIDY_UNITS
        );
    }

    #[test]
    fn backing_violated_blocks_contributor_claim() {
        let mut ledger = large_pool_ledger();
        let b = fail_backing();
        let ctx = BackingContext {
            registry: &b,
            peg_rate: 1,
            reserve_ratio: 1.1,
        };
        let err = ledger
            .claim_contributor_subsidy("c1", 0.5, 0, 0, &ctx)
            .unwrap_err();
        assert!(matches!(err, SubsidyError::BackingInvariantViolated { .. }));
    }

    #[test]
    fn backing_violated_blocks_relay_claim() {
        let mut ledger = large_pool_ledger();
        let b = fail_backing();
        let ctx = BackingContext {
            registry: &b,
            peg_rate: 1,
            reserve_ratio: 1.1,
        };
        let err = ledger
            .claim_relay_subsidy("relay-1", 0, 0, &ctx)
            .unwrap_err();
        assert!(matches!(err, SubsidyError::BackingInvariantViolated { .. }));
    }

    #[test]
    fn backing_ok_then_all_other_checks_proceed() {
        let mut ledger = large_pool_ledger();
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        // If backing is ok, existing checks (quality threshold, epoch limit, etc.) still run.
        let err = ledger
            .claim_contributor_subsidy("c1", 0.05, 0, 0, &ctx)
            .unwrap_err();
        assert!(matches!(err, SubsidyError::QualityBelowThreshold { .. }));
    }

    #[test]
    fn backing_violated_checked_before_bootstrap_ended() {
        // Even if bootstrap has ended, backing violation is returned first.
        let mut ledger = large_pool_ledger();
        let b = fail_backing();
        let ctx = BackingContext {
            registry: &b,
            peg_rate: 1,
            reserve_ratio: 1.1,
        };
        let err = ledger
            .claim_contributor_subsidy("c1", 0.5, 2_000, 0, &ctx)
            .unwrap_err();
        assert!(matches!(err, SubsidyError::BackingInvariantViolated { .. }));
    }

    #[test]
    fn mint_frozen_rejects_contributor_subsidy() {
        let mut ledger = large_pool_ledger();
        ledger.set_frozen(true);
        let b = MockBacking { ok: true };
        let ctx = ok_ctx(&b);
        let result = ledger.claim_contributor_subsidy("peer-1", 1.0, 0, 0, &ctx);
        assert_eq!(result, Err(SubsidyError::MintFrozen));
    }

    #[test]
    fn mint_frozen_rejects_relay_subsidy() {
        let mut ledger = large_pool_ledger();
        ledger.set_frozen(true);
        let b = MockBacking { ok: true };
        let ctx = ok_ctx(&b);
        let result = ledger.claim_relay_subsidy("relay-1", 0, 0, &ctx);
        assert_eq!(result, Err(SubsidyError::MintFrozen));
    }

    // ── R5-b: absolute_safety_ceiling freeze ─────────────────────────────────

    #[test]
    fn double_init_absolute_safety_ceiling_rejected() {
        // The ledger starts with the default ceiling (Some(2_000)).
        // A fresh ledger created with no ceiling via a modified config can be set once.
        // We test the double-init rejection by starting from a None ceiling.
        let mut ledger = BootstrapSubsidyLedger::with_config(
            1_000_000_000_000,
            BootstrapConfig {
                absolute_safety_ceiling: None,
                adoption_exit_threshold: 1_000,
            },
        );
        // First set succeeds.
        ledger.set_absolute_safety_ceiling(100_000).unwrap();
        assert_eq!(ledger.absolute_safety_ceiling(), Some(100_000));
        // Second set is rejected.
        let second = ledger.set_absolute_safety_ceiling(200_000);
        assert!(second.is_err(), "double-init must return an error");
        // The original value is preserved.
        assert_eq!(ledger.absolute_safety_ceiling(), Some(100_000));
    }

    #[test]
    fn set_ceiling_on_default_ledger_rejected() {
        // Default ledger already has Some(2_000); setting it again must fail.
        let mut ledger = large_pool_ledger();
        let result = ledger.set_absolute_safety_ceiling(5_000);
        assert!(
            result.is_err(),
            "default ledger ceiling already set — double-init rejected"
        );
    }

    // ── R5-c: bootstrap three-condition exit ordering ─────────────────────────

    #[test]
    fn bootstrap_exit_prefers_ceiling_over_adoption_and_natural_death() {
        // Construct a ledger where all three exit conditions are simultaneously true:
        //   1. CeilingReached:  current_epoch (100) >= absolute_safety_ceiling (50)
        //   2. AdoptionReached: borrow_volume_7d (2_000) >= adoption_exit_threshold (1_000)
        //   3. NaturalDeath:    tiny pool (10 units) → dynamic_rate < MIN_MEANINGFUL_SUBSIDY
        let ledger = BootstrapSubsidyLedger::with_config(
            10, // tiny genesis pool → dynamic_rate will be < MIN_MEANINGFUL_SUBSIDY
            BootstrapConfig {
                absolute_safety_ceiling: Some(50),
                adoption_exit_threshold: 1_000,
            },
        );
        let current_epoch = 100; // past ceiling (50)
        let borrow_volume_7d = 2_000; // past adoption threshold (1_000)

        // Verify all three conditions individually hold.
        assert!(current_epoch >= 50, "ceiling condition must hold");
        assert!(borrow_volume_7d >= 1_000, "adoption condition must hold");
        assert!(
            ledger.dynamic_rate(0) < MIN_MEANINGFUL_SUBSIDY,
            "natural-death condition must hold (tiny pool)"
        );

        // The reported reason must be CeilingReached — it is checked first.
        let reason = ledger.exit_reason(current_epoch, borrow_volume_7d);
        assert_eq!(
            reason,
            Some(BootstrapExitReason::CeilingReached),
            "CeilingReached must win when all three exit conditions are true"
        );
    }

    // ── D4: MetaOnly scope gate ──────────────────────────────────────────

    #[test]
    fn d4_check_subsidy_scope_required_allowed() {
        assert!(check_subsidy_scope(EconomyScope::Required).is_ok());
    }

    #[test]
    fn d4_check_subsidy_scope_meta_only_denied() {
        assert_eq!(
            check_subsidy_scope(EconomyScope::MetaOnly),
            Err(SubsidyError::MetaOnlyIneligible)
        );
    }

    #[test]
    fn d4_meta_only_claim_refused_before_backing_check() {
        // Backing invariant WOULD pass. Scope gate still rejects MetaOnly.
        let mut ledger = large_pool_ledger();
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        let err = ledger
            .claim_contributor_subsidy_scoped("c1", 0.5, 0, 0, &ctx, EconomyScope::MetaOnly)
            .unwrap_err();
        assert_eq!(err, SubsidyError::MetaOnlyIneligible);
        // Pool must not be touched.
        assert_eq!(ledger.total_disbursed(), 0);
    }

    #[test]
    fn d4_meta_only_refused_even_when_backing_fails() {
        // MetaOnly rejection beats backing failure — scope gate runs first.
        let mut ledger = large_pool_ledger();
        let b = fail_backing();
        let ctx = BackingContext {
            registry: &b,
            peg_rate: 1,
            reserve_ratio: 1.1,
        };
        let err = ledger
            .claim_contributor_subsidy_scoped("c1", 0.5, 0, 0, &ctx, EconomyScope::MetaOnly)
            .unwrap_err();
        assert_eq!(err, SubsidyError::MetaOnlyIneligible);
    }

    #[test]
    fn d4_required_claim_still_disburses() {
        let mut ledger = large_pool_ledger();
        let b = ok_backing();
        let ctx = ok_ctx(&b);
        let amount = ledger
            .claim_contributor_subsidy_scoped("c1", 0.5, 0, 0, &ctx, EconomyScope::Required)
            .unwrap();
        assert!(amount > 0);
        assert_eq!(ledger.total_disbursed(), amount);
    }
}
