//! `drift` — Drift #C. Bonded commit-reveal gate for execution drift and an
//! EMA price-tracker shared across the drift surface.
//!
//! * [`DriftBondLedger`] — authoritative store of posted bonds; validates
//!   per-class floor/ceiling, hard-ceiling carve-outs and resolution verdicts
//!   against [`urace_config::DriftGuardConfig`]. Resolution emits
//!   [`DriftOutcome`] which Drift #D / #E / #F consume.
//! * [`DriftMarket`] — integer-math EMA tracker, one price slot per
//!   [`CapabilityClass`]. Determinism: fixed-point bps throughout; no floats.
//!
//! Authority-boundary invariant (CLAUDE.md): callers are expected to have
//! cleared [`urace_authority::AuthorizationPipeline`] with the
//! `drift.bond.post` / `drift.bond.resolve` capabilities before invoking the
//! ledger. The ledger itself enforces fail-closed economics (hard-ceiling,
//! floor, self-resolution).
//!
//! Separation-of-duties invariant (CLAUDE.md): a bond's `posted_by` may never
//! resolve its own bond; enforced in [`DriftBondLedger::resolve`]. This
//! extends `urace_economics::duties::check_contributor_not_verifier` to the
//! drift-bond surface.

use crate::drift_metrics::DriftMetrics;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;
use urace_config::{CapabilityClass, DriftGuardConfig, SlashCurve};

/// Lifecycle of a posted bond.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BondState {
    /// Posted; pending drift resolution.
    Posted,
    /// Resolved cleanly (admitted / warn-only / bond-covered).
    Resolved,
    /// Resolved with slash (shortfall).
    Slashed,
}

/// Snapshot of a posted bond.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriftBond {
    pub id: u64,
    pub class: CapabilityClass,
    pub posted_by: String,
    pub amount_units: u64,
    pub required_units: u64,
    pub k_bps_at_post: u32,
    pub market_price_bps_at_post: u32,
    pub curve: SlashCurve,
    pub posted_at_epoch: u64,
    pub state: BondState,
}

/// Verdict surface produced by [`DriftBondLedger::resolve`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum DriftOutcome {
    /// Zero drift — bond is refunded in full. No premium.
    Admitted,
    /// Drift ≤ warn threshold. Bond refunded in full; downstream raises Warn.
    WarnOnly { drift_bps: u32 },
    /// Drift in (warn, deny) band. Bond refunded in full plus `premium_units`.
    BondCovered {
        drift_bps: u32,
        premium_units: u64,
    },
    /// Drift ≥ deny threshold. Bond slashed per [`SlashCurve`].
    Shortfall {
        drift_bps: u32,
        slash_units: u64,
    },
    /// Class is hard-ceiling: caller must not be here — resolution refuses
    /// outright so the ledger never records a slashed bond on a non-bondable
    /// class. Emitted only when post() is called in an inconsistent state.
    HardCeilingDeny,
}

/// Errors surfaced by the drift ledger. Fail-closed by construction: every
/// variant collapses to Deny in the caller's authority pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum DriftBondError {
    #[error("class {class:?} is on the hard-ceiling; bonds are non-bondable")]
    HardCeiling { class: CapabilityClass },
    #[error("bond amount {got} below required {required}")]
    AmountBelowRequired { required: u64, got: u64 },
    #[error("bond amount {got} below per-class floor {floor}")]
    AmountBelowFloor { floor: u64, got: u64 },
    #[error("bond amount {got} above per-class ceiling {ceiling}")]
    AmountAboveCeiling { ceiling: u64, got: u64 },
    #[error("bond {id} unknown")]
    UnknownBond { id: u64 },
    #[error("bond {id} already resolved or slashed")]
    AlreadyResolved { id: u64 },
    #[error("principal {principal:?} may not resolve its own bond {bond_id}")]
    SelfResolution { bond_id: u64, principal: String },
    #[error("missing per-class config for {class:?}: {field}")]
    MissingClassConfig {
        class: CapabilityClass,
        field: &'static str,
    },
}

/// Authoritative store of posted drift bonds. In-process; durability is a
/// Drift #F concern (`urace-ledger::drift_outcome_journal`).
#[derive(Debug, Default)]
pub struct DriftBondLedger {
    bonds: BTreeMap<u64, DriftBond>,
    next_id: u64,
    metrics: DriftMetrics,
}

impl DriftBondLedger {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Prometheus-style gauge surface. Read-only accessor; call-sites increment
    /// through the ledger's own `post` / `resolve` paths.
    #[must_use]
    pub fn metrics(&self) -> &DriftMetrics {
        &self.metrics
    }

    /// Post a bond. Fails closed on any config mismatch or hard-ceiling
    /// violation. Returns the new bond id.
    pub fn post(
        &mut self,
        class: CapabilityClass,
        principal: &str,
        amount_units: u64,
        posted_at_epoch: u64,
        config: &DriftGuardConfig,
        market: &DriftMarket,
    ) -> Result<u64, DriftBondError> {
        if config.hard_ceiling_axes.contains(&class) {
            self.metrics.rejected_hard_ceiling.inc();
            self.metrics.outcome_hard_ceiling_deny.inc();
            return Err(DriftBondError::HardCeiling { class });
        }
        let k_bps = *config
            .k_multiplier_bps
            .get(&class)
            .ok_or(DriftBondError::MissingClassConfig {
                class,
                field: "k_multiplier_bps",
            })?;
        let min = *config
            .min_bond_units
            .get(&class)
            .ok_or(DriftBondError::MissingClassConfig {
                class,
                field: "min_bond_units",
            })?;
        let max = *config
            .max_bond_units
            .get(&class)
            .ok_or(DriftBondError::MissingClassConfig {
                class,
                field: "max_bond_units",
            })?;
        let curve =
            *config
                .bond_slash_curve
                .get(&class)
                .ok_or(DriftBondError::MissingClassConfig {
                    class,
                    field: "bond_slash_curve",
                })?;
        let price = market.price(class);
        let base = (price as u64).saturating_mul(k_bps as u64) / 10_000;
        let required = base.max(min);
        if amount_units < required {
            self.metrics.rejected_amount_below.inc();
            return Err(DriftBondError::AmountBelowRequired {
                required,
                got: amount_units,
            });
        }
        if amount_units < min {
            self.metrics.rejected_amount_below.inc();
            return Err(DriftBondError::AmountBelowFloor {
                floor: min,
                got: amount_units,
            });
        }
        if max > 0 && amount_units > max {
            self.metrics.rejected_amount_below.inc();
            return Err(DriftBondError::AmountAboveCeiling {
                ceiling: max,
                got: amount_units,
            });
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.bonds.insert(
            id,
            DriftBond {
                id,
                class,
                posted_by: principal.to_owned(),
                amount_units,
                required_units: required,
                k_bps_at_post: k_bps,
                market_price_bps_at_post: price,
                curve,
                posted_at_epoch,
                state: BondState::Posted,
            },
        );
        self.metrics.posts_total.inc();
        self.metrics.bonded_units_total.add(amount_units);
        Ok(id)
    }

    /// Resolve a bond against observed drift. Enforces separation-of-duties
    /// (`posted_by != resolver`).
    pub fn resolve(
        &mut self,
        id: u64,
        resolver: &str,
        drift_bps: u32,
        config: &DriftGuardConfig,
    ) -> Result<DriftOutcome, DriftBondError> {
        let bond = self
            .bonds
            .get_mut(&id)
            .ok_or(DriftBondError::UnknownBond { id })?;
        if bond.state != BondState::Posted {
            return Err(DriftBondError::AlreadyResolved { id });
        }
        if bond.posted_by == resolver {
            self.metrics.rejected_self_resolution.inc();
            return Err(DriftBondError::SelfResolution {
                bond_id: id,
                principal: resolver.to_owned(),
            });
        }
        let warn = *config.warn_threshold_bps.get(&bond.class).unwrap_or(&0);
        let deny = *config.deny_threshold_bps.get(&bond.class).unwrap_or(&0);
        let premium_bps = *config.premium_bps.get(&bond.class).unwrap_or(&0);
        let outcome = if drift_bps <= warn {
            bond.state = BondState::Resolved;
            if drift_bps == 0 {
                DriftOutcome::Admitted
            } else {
                DriftOutcome::WarnOnly { drift_bps }
            }
        } else if drift_bps >= deny {
            bond.state = BondState::Slashed;
            let slash_bps = bond.curve.slash_bps(drift_bps);
            let slash_units = bond
                .amount_units
                .saturating_mul(slash_bps as u64)
                / 10_000;
            DriftOutcome::Shortfall {
                drift_bps,
                slash_units,
            }
        } else {
            bond.state = BondState::Resolved;
            let premium_units = bond
                .amount_units
                .saturating_mul(premium_bps as u64)
                / 10_000;
            DriftOutcome::BondCovered {
                drift_bps,
                premium_units,
            }
        };
        self.metrics.resolves_total.inc();
        self.metrics.drift_bps.observe(drift_bps);
        match &outcome {
            DriftOutcome::Admitted => {
                self.metrics.outcome_admitted.inc();
            }
            DriftOutcome::WarnOnly { .. } => {
                self.metrics.outcome_warn_only.inc();
            }
            DriftOutcome::BondCovered { premium_units, .. } => {
                self.metrics.outcome_bond_covered.inc();
                self.metrics.premium_units_total.add(*premium_units);
            }
            DriftOutcome::Shortfall { slash_units, .. } => {
                self.metrics.outcome_shortfall.inc();
                self.metrics.slashed_units_total.add(*slash_units);
            }
            DriftOutcome::HardCeilingDeny => {
                self.metrics.outcome_hard_ceiling_deny.inc();
            }
        }
        Ok(outcome)
    }

    #[must_use]
    pub fn get(&self, id: u64) -> Option<&DriftBond> {
        self.bonds.get(&id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.bonds.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bonds.is_empty()
    }

    /// Deterministic iterator over bonds sorted by id.
    pub fn iter(&self) -> impl Iterator<Item = (&u64, &DriftBond)> {
        self.bonds.iter()
    }
}

/// EMA price tracker per [`CapabilityClass`]. Integer bps throughout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriftMarket {
    ema_price_bps: BTreeMap<CapabilityClass, u32>,
}

impl Default for DriftMarket {
    fn default() -> Self {
        Self::new()
    }
}

impl DriftMarket {
    /// New market seeded at 10_000 bps (= 1.0×) for every class. Replay-safe:
    /// identical seeds yield identical price histories.
    #[must_use]
    pub fn new() -> Self {
        let mut m = BTreeMap::new();
        for c in CapabilityClass::ALL {
            m.insert(*c, 10_000);
        }
        Self { ema_price_bps: m }
    }

    #[must_use]
    pub fn price(&self, class: CapabilityClass) -> u32 {
        *self.ema_price_bps.get(&class).unwrap_or(&10_000)
    }

    /// Record a new sample; EMA formula is
    /// `new = (old × (10_000 − α) + sample × α) / 10_000`, clamped at the
    /// u32 range. α beyond 10_000 is clamped so the market never drifts
    /// outside the [sample, old] band.
    pub fn record_sample(
        &mut self,
        class: CapabilityClass,
        sample_bps: u32,
        config: &DriftGuardConfig,
    ) {
        let alpha = config.market_ema_alpha_bps.min(10_000) as u64;
        let old = self.price(class) as u64;
        let sample = sample_bps as u64;
        let new = (old.saturating_mul(10_000 - alpha) + sample.saturating_mul(alpha)) / 10_000;
        let clamped = new.min(u32::MAX as u64) as u32;
        self.ema_price_bps.insert(class, clamped);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_config::ProfileLabel;

    fn cfg() -> DriftGuardConfig {
        DriftGuardConfig::from_profile(ProfileLabel::Balanced)
    }

    fn mkt() -> DriftMarket {
        DriftMarket::new()
    }

    #[test]
    fn post_rejects_hard_ceiling_class() {
        let mut led = DriftBondLedger::new();
        let err = led
            .post(CapabilityClass::Custody, "alice", 1_000, 1, &cfg(), &mkt())
            .unwrap_err();
        assert!(matches!(err, DriftBondError::HardCeiling { .. }));
    }

    #[test]
    fn post_accepts_bondable_class() {
        let mut led = DriftBondLedger::new();
        let id = led
            .post(
                CapabilityClass::Execution,
                "alice",
                1_000_000,
                1,
                &cfg(),
                &mkt(),
            )
            .unwrap();
        assert_eq!(id, 0);
        assert_eq!(led.len(), 1);
    }

    #[test]
    fn post_rejects_amount_below_required() {
        let mut led = DriftBondLedger::new();
        let err = led
            .post(CapabilityClass::Execution, "alice", 1, 1, &cfg(), &mkt())
            .unwrap_err();
        assert!(matches!(
            err,
            DriftBondError::AmountBelowRequired { .. }
        ));
    }

    #[test]
    fn resolve_admitted_at_zero_drift() {
        let mut led = DriftBondLedger::new();
        let id = led
            .post(
                CapabilityClass::Execution,
                "alice",
                1_000_000,
                1,
                &cfg(),
                &mkt(),
            )
            .unwrap();
        let out = led.resolve(id, "bob", 0, &cfg()).unwrap();
        assert_eq!(out, DriftOutcome::Admitted);
    }

    #[test]
    fn resolve_warn_only_under_warn_threshold() {
        let config = cfg();
        let warn = config.warn_threshold_bps[&CapabilityClass::Execution];
        let mut led = DriftBondLedger::new();
        let id = led
            .post(
                CapabilityClass::Execution,
                "alice",
                1_000_000,
                1,
                &config,
                &mkt(),
            )
            .unwrap();
        let out = led.resolve(id, "bob", warn, &config).unwrap();
        matches!(out, DriftOutcome::WarnOnly { .. })
            .then_some(())
            .expect("warn-only");
    }

    #[test]
    fn resolve_bond_covered_between_warn_and_deny() {
        let config = cfg();
        let warn = config.warn_threshold_bps[&CapabilityClass::Execution];
        let deny = config.deny_threshold_bps[&CapabilityClass::Execution];
        let mid = (warn + deny) / 2;
        let mut led = DriftBondLedger::new();
        let id = led
            .post(
                CapabilityClass::Execution,
                "alice",
                1_000_000,
                1,
                &config,
                &mkt(),
            )
            .unwrap();
        let out = led.resolve(id, "bob", mid, &config).unwrap();
        matches!(out, DriftOutcome::BondCovered { .. })
            .then_some(())
            .expect("bond-covered");
    }

    #[test]
    fn resolve_shortfall_slashes_at_deny_threshold() {
        let config = cfg();
        let deny = config.deny_threshold_bps[&CapabilityClass::Execution];
        let mut led = DriftBondLedger::new();
        let id = led
            .post(
                CapabilityClass::Execution,
                "alice",
                1_000_000,
                1,
                &config,
                &mkt(),
            )
            .unwrap();
        let out = led.resolve(id, "bob", deny, &config).unwrap();
        matches!(out, DriftOutcome::Shortfall { .. })
            .then_some(())
            .expect("shortfall");
    }

    #[test]
    fn resolve_rejects_self_resolution() {
        let mut led = DriftBondLedger::new();
        let id = led
            .post(
                CapabilityClass::Execution,
                "alice",
                1_000_000,
                1,
                &cfg(),
                &mkt(),
            )
            .unwrap();
        let err = led.resolve(id, "alice", 0, &cfg()).unwrap_err();
        assert!(matches!(err, DriftBondError::SelfResolution { .. }));
    }

    #[test]
    fn resolve_rejects_double_resolve() {
        let mut led = DriftBondLedger::new();
        let id = led
            .post(
                CapabilityClass::Execution,
                "alice",
                1_000_000,
                1,
                &cfg(),
                &mkt(),
            )
            .unwrap();
        led.resolve(id, "bob", 0, &cfg()).unwrap();
        let err = led.resolve(id, "bob", 0, &cfg()).unwrap_err();
        assert!(matches!(err, DriftBondError::AlreadyResolved { .. }));
    }

    #[test]
    fn resolve_rejects_unknown_bond() {
        let mut led = DriftBondLedger::new();
        let err = led.resolve(42, "bob", 0, &cfg()).unwrap_err();
        assert!(matches!(err, DriftBondError::UnknownBond { .. }));
    }

    #[test]
    fn market_price_defaults_to_1x() {
        let m = DriftMarket::new();
        assert_eq!(m.price(CapabilityClass::Execution), 10_000);
    }

    #[test]
    fn market_ema_moves_toward_sample() {
        let mut m = DriftMarket::new();
        let c = cfg();
        // with alpha 500 (5%), one sample at 20_000 moves price up.
        m.record_sample(CapabilityClass::Execution, 20_000, &c);
        let p = m.price(CapabilityClass::Execution);
        assert!(p > 10_000 && p < 20_000, "got {p}");
    }

    #[test]
    fn market_zero_alpha_is_stable() {
        let mut m = DriftMarket::new();
        let mut c = cfg();
        c.market_ema_alpha_bps = 0;
        m.record_sample(CapabilityClass::Execution, 50_000, &c);
        assert_eq!(m.price(CapabilityClass::Execution), 10_000);
    }

    #[test]
    fn market_full_alpha_clamps_sample() {
        let mut m = DriftMarket::new();
        let mut c = cfg();
        c.market_ema_alpha_bps = 10_000;
        m.record_sample(CapabilityClass::Execution, 7_500, &c);
        assert_eq!(m.price(CapabilityClass::Execution), 7_500);
    }

    #[test]
    fn market_replay_determinism() {
        let samples: &[u32] = &[9_000, 11_000, 10_500, 10_800];
        let mut a = DriftMarket::new();
        let mut b = DriftMarket::new();
        let c = cfg();
        for s in samples {
            a.record_sample(CapabilityClass::Execution, *s, &c);
            b.record_sample(CapabilityClass::Execution, *s, &c);
        }
        assert_eq!(
            a.price(CapabilityClass::Execution),
            b.price(CapabilityClass::Execution)
        );
    }

    #[test]
    fn metrics_count_posts_and_bonded_units() {
        let mut led = DriftBondLedger::new();
        led.post(
            CapabilityClass::Execution,
            "alice",
            1_000_000,
            1,
            &cfg(),
            &mkt(),
        )
        .unwrap();
        let s = led.metrics().snapshot();
        assert_eq!(s.posts_total, 1);
        assert_eq!(s.bonded_units_total, 1_000_000);
    }

    #[test]
    fn metrics_count_hard_ceiling_rejection() {
        let mut led = DriftBondLedger::new();
        led.post(CapabilityClass::Custody, "alice", 1_000, 1, &cfg(), &mkt())
            .unwrap_err();
        let s = led.metrics().snapshot();
        assert_eq!(s.rejected_hard_ceiling, 1);
        assert_eq!(s.outcome_hard_ceiling_deny, 1);
        assert_eq!(s.posts_total, 0);
    }

    #[test]
    fn metrics_count_self_resolution_rejection() {
        let mut led = DriftBondLedger::new();
        let id = led
            .post(
                CapabilityClass::Execution,
                "alice",
                1_000_000,
                1,
                &cfg(),
                &mkt(),
            )
            .unwrap();
        led.resolve(id, "alice", 0, &cfg()).unwrap_err();
        let s = led.metrics().snapshot();
        assert_eq!(s.rejected_self_resolution, 1);
        assert_eq!(s.resolves_total, 0);
    }

    #[test]
    fn metrics_drift_histogram_and_outcome_counters() {
        let config = cfg();
        let deny = config.deny_threshold_bps[&CapabilityClass::Execution];
        let mut led = DriftBondLedger::new();
        let id = led
            .post(
                CapabilityClass::Execution,
                "alice",
                1_000_000,
                1,
                &config,
                &mkt(),
            )
            .unwrap();
        led.resolve(id, "bob", deny, &config).unwrap();
        let s = led.metrics().snapshot();
        assert_eq!(s.resolves_total, 1);
        assert_eq!(s.outcome_shortfall, 1);
        assert_eq!(s.drift_bps.count, 1);
        assert!(s.slashed_units_total > 0);
    }

    #[test]
    fn ledger_iter_is_sorted_by_id() {
        let mut led = DriftBondLedger::new();
        for _ in 0..3 {
            led.post(
                CapabilityClass::Execution,
                "alice",
                1_000_000,
                1,
                &cfg(),
                &mkt(),
            )
            .unwrap();
        }
        let ids: Vec<u64> = led.iter().map(|(_, b)| b.id).collect();
        assert_eq!(ids, vec![0, 1, 2]);
    }
}
