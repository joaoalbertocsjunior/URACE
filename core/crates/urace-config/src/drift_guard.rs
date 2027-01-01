//! Drift guard — single source of truth for the bonded commit-reveal drift
//! market (Drift #A).
//!
//! # Design
//!
//! Drift protection is a **market-pricing guardrail**, not a boolean gate.
//! A plan that proposes creative-but-risky execution may be allowed if its
//! proposer posts a bond that economically covers the drift's expected cost.
//! A plan touching a *hard-ceiling* capability class is denied regardless of
//! bond — those axes are non-negotiable safety invariants.
//!
//! All fields are `BTreeMap<CapabilityClass, …>` so the canonical byte
//! encoding is deterministic. Integer-only (`bps` = basis points = 1/10_000)
//! math throughout. No floats.
//!
//! # Zero-config UX
//!
//! A new install with no `drift_guard` section loads [`DriftGuardConfig::balanced`]
//! and operates. Non-power users never touch this crate. Power users tune
//! per-field via the authority-gated `ConfigTune` verb (Drift #B).
//!
//! # 3-tier authority
//!
//! * **Soft** — `warn_threshold_bps`, `k_multiplier_bps` within ±20% band.
//! * **Hard** — `bond_threshold_bps`, `slash_curve`, `axis_weights`,
//!   `min/max_bond_units`, `premium_bps`, `market_ema_alpha_bps`,
//!   `sybil_bond_scaling`, profile rotation.
//! * **Constitutional** — `hard_ceiling_axes` removal, `MIN_K_BPS` floor
//!   change, implicit-class list change.
//!
//! # Scope attenuation
//!
//! Tightening-only: `Overlay ⊆ Module ⊆ Product ⊆ Node`. A child scope may
//! raise bond thresholds, lower warn thresholds, add to `hard_ceiling_axes`;
//! never the reverse. See [`DriftGuardConfig::merge_scoped`].

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Floor on `k_multiplier_bps` — never let the required bond be less than
/// 1.0× the estimated drift cost. Changing this is a **Constitutional**
/// action.
pub const MIN_K_BPS: u32 = 10_000;

/// Cap on `k_multiplier_bps` — guards against pathological config pushing
/// 1_000_000× bond requirements.
pub const MAX_K_BPS: u32 = 1_000_000;

/// Cap on `warn_threshold_bps` — a warn threshold ≥ 100% drift is nonsense.
pub const MAX_THRESHOLD_BPS: u32 = 9_999;

/// Cap on `premium_bps` — surplus bond reward can never exceed 50% of bond.
pub const MAX_PREMIUM_BPS: u32 = 5_000;

/// Cap on `market_ema_alpha_bps` — EMA smoothing factor is a fraction in bps.
pub const MAX_EMA_ALPHA_BPS: u32 = 10_000;

/// Capability classes used to key every per-class drift configuration map.
///
/// The seven *hard-ceiling* classes (`Custody`, `Upgrade`, `Governance`,
/// `Consensus`, `Mint`, `Peg`, `Reserve`) are automatically added to
/// `hard_ceiling_axes` by every preset. Operators may add more; removing
/// one requires a **Constitutional** tune.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CapabilityClass {
    // Hard-ceiling set — non-bondable by default. ────────────────────
    Custody,
    Upgrade,
    Governance,
    Consensus,
    Mint,
    Peg,
    Reserve,
    // Bondable execution surface. ───────────────────────────────────
    Execution,
    Composition,
    Context,
    Lint,
    Documentation,
    Metrics,
    Settlement,
    Economics,
    Other,
}

impl CapabilityClass {
    /// The seven classes implicitly added to `hard_ceiling_axes` by every
    /// preset. Changing this list is a **Constitutional** action.
    pub const IMPLICIT_HARD_CEILING: &'static [CapabilityClass] = &[
        CapabilityClass::Custody,
        CapabilityClass::Upgrade,
        CapabilityClass::Governance,
        CapabilityClass::Consensus,
        CapabilityClass::Mint,
        CapabilityClass::Peg,
        CapabilityClass::Reserve,
    ];

    /// All classes, in deterministic order. Used by preset builders.
    pub const ALL: &'static [CapabilityClass] = &[
        CapabilityClass::Custody,
        CapabilityClass::Upgrade,
        CapabilityClass::Governance,
        CapabilityClass::Consensus,
        CapabilityClass::Mint,
        CapabilityClass::Peg,
        CapabilityClass::Reserve,
        CapabilityClass::Execution,
        CapabilityClass::Composition,
        CapabilityClass::Context,
        CapabilityClass::Lint,
        CapabilityClass::Documentation,
        CapabilityClass::Metrics,
        CapabilityClass::Settlement,
        CapabilityClass::Economics,
        CapabilityClass::Other,
    ];
}

/// Dimensions along which drift is measured. Each axis carries an independent
/// weight (`axis_weights`), so a class can treat timing skew as cheap while
/// scope broadening is expensive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DriftAxis {
    CostOverrun,
    ScopeBroadening,
    AuthorityDrift,
    TimingSkew,
    OutputShape,
    ToolUseExpansion,
    DataExfilRisk,
}

impl DriftAxis {
    pub const ALL: &'static [DriftAxis] = &[
        DriftAxis::CostOverrun,
        DriftAxis::ScopeBroadening,
        DriftAxis::AuthorityDrift,
        DriftAxis::TimingSkew,
        DriftAxis::OutputShape,
        DriftAxis::ToolUseExpansion,
        DriftAxis::DataExfilRisk,
    ];
}

/// Bond-slash curves. `Cliff { grace_bps }` returns zero slash below the grace
/// band and full slash above — useful for thresholds that are either "OK" or
/// "catastrophic" with little middle ground.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields, tag = "kind")]
pub enum SlashCurve {
    Linear,
    Quadratic,
    Cubic,
    Cliff { grace_bps: u32 },
}

impl SlashCurve {
    /// Compute slash amount in bps of the posted bond given a shortfall in
    /// bps. Fail-closed: oversized shortfall clamps to 10_000 bps (full slash).
    pub const fn slash_bps(self, shortfall_bps: u32) -> u32 {
        let s = if shortfall_bps > 10_000 {
            10_000
        } else {
            shortfall_bps
        };
        match self {
            SlashCurve::Linear => s,
            SlashCurve::Quadratic => ((s as u64).saturating_mul(s as u64) / 10_000) as u32,
            SlashCurve::Cubic => {
                let sq = (s as u64).saturating_mul(s as u64) / 10_000;
                (sq.saturating_mul(s as u64) / 10_000) as u32
            }
            SlashCurve::Cliff { grace_bps } => {
                if s <= grace_bps {
                    0
                } else {
                    10_000
                }
            }
        }
    }
}

/// Human-facing profile label. Every preset carries one; `set-profile` tunes
/// swap the whole config atomically to the matching preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ProfileLabel {
    Conservative,
    Balanced,
    Exploratory,
    Research,
}

/// Validation errors surfaced by [`DriftGuardConfig::validate`] and
/// [`DriftGuardConfig::merge_scoped`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DriftGuardConfigError {
    #[error("k_multiplier_bps for {class:?} below MIN_K_BPS floor: {got} < {MIN_K_BPS}")]
    KMultiplierBelowFloor { class: CapabilityClass, got: u32 },
    #[error("k_multiplier_bps for {class:?} above MAX_K_BPS ceiling: {got} > {MAX_K_BPS}")]
    KMultiplierAboveCeiling { class: CapabilityClass, got: u32 },
    #[error("threshold ordering violated for {class:?}: warn={warn} bond={bond} deny={deny}")]
    ThresholdOrdering {
        class: CapabilityClass,
        warn: u32,
        bond: u32,
        deny: u32,
    },
    #[error("threshold out of range for {class:?}: {got} > {MAX_THRESHOLD_BPS}")]
    ThresholdOutOfRange { class: CapabilityClass, got: u32 },
    #[error("bond range inverted for {class:?}: min={min} > max={max}")]
    BondRangeInverted {
        class: CapabilityClass,
        min: u64,
        max: u64,
    },
    #[error("premium_bps for {class:?} exceeds cap: {got} > {MAX_PREMIUM_BPS}")]
    PremiumOutOfRange { class: CapabilityClass, got: u32 },
    #[error("market_ema_alpha_bps exceeds cap: {got} > {MAX_EMA_ALPHA_BPS}")]
    EmaAlphaOutOfRange { got: u32 },
    #[error("missing per-class entry for {class:?} in {field}")]
    MissingClassEntry {
        class: CapabilityClass,
        field: &'static str,
    },
    #[error(
        "attenuation violation: child scope widened `{field}` for {class:?} ({child} vs parent {parent})"
    )]
    AttenuationViolation {
        field: &'static str,
        class: CapabilityClass,
        child: String,
        parent: String,
    },
    #[error("attenuation violation: child scope removed hard-ceiling class {class:?}")]
    HardCeilingRemoved { class: CapabilityClass },
    #[error("realized_window_epochs must be > 0")]
    ZeroRealizedWindow,
}

/// Single source of truth for drift-guard configuration. Every downstream
/// crate (urace-economics bond + market, urace-goals drift_detector,
/// urace-context drift mirror, urace-governance proposal/breaker) reads
/// from this type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct DriftGuardConfig {
    /// Required-bond multiplier, bps. Minimum [`MIN_K_BPS`] (= 1.0×).
    pub k_multiplier_bps: BTreeMap<CapabilityClass, u32>,
    /// Per-class per-axis weights (bps). Sum per class normalizes at use-site.
    pub axis_weights: BTreeMap<CapabilityClass, BTreeMap<DriftAxis, u32>>,
    /// Warn threshold — raise a verdict surface Warn but allow dispatch.
    pub warn_threshold_bps: BTreeMap<CapabilityClass, u32>,
    /// Bond threshold — require a bond post before dispatch.
    pub bond_threshold_bps: BTreeMap<CapabilityClass, u32>,
    /// Deny threshold — hard-reject regardless of bond.
    pub deny_threshold_bps: BTreeMap<CapabilityClass, u32>,
    /// Shape of the slash curve applied on realized-shortfall.
    pub bond_slash_curve: BTreeMap<CapabilityClass, SlashCurve>,
    /// Minimum bond units required per class (floor).
    pub min_bond_units: BTreeMap<CapabilityClass, u64>,
    /// Maximum bond units allowed per class (ceiling).
    pub max_bond_units: BTreeMap<CapabilityClass, u64>,
    /// Surplus-refund premium in bps of posted bond (reward for correct risk
    /// pricing).
    pub premium_bps: BTreeMap<CapabilityClass, u32>,
    /// Window for `RealizedScope` collection before bond resolves.
    pub realized_window_epochs: u64,
    /// Hard-ceiling classes — non-bondable. Deny regardless of bond.
    pub hard_ceiling_axes: BTreeSet<CapabilityClass>,
    /// EMA smoothing factor for the market price (bps). 0 = no update,
    /// 10_000 = always use latest sample.
    pub market_ema_alpha_bps: u32,
    /// Per-class sybil-collateral scaling (bps). Multiplies the bond
    /// requirement by `(10_000 + scaling) / 10_000` when the proposer's
    /// sybil weight is weak.
    pub sybil_bond_scaling: BTreeMap<CapabilityClass, u32>,
    /// Human-facing profile label. Matches `balanced()` by default.
    pub profile: ProfileLabel,
}

impl Default for DriftGuardConfig {
    fn default() -> Self {
        Self::balanced()
    }
}

fn fill_uniform<T: Copy>(v: T) -> BTreeMap<CapabilityClass, T> {
    let mut m = BTreeMap::new();
    for c in CapabilityClass::ALL {
        m.insert(*c, v);
    }
    m
}

fn default_axis_weights(per_axis_bps: u32) -> BTreeMap<CapabilityClass, BTreeMap<DriftAxis, u32>> {
    let mut outer = BTreeMap::new();
    for c in CapabilityClass::ALL {
        let mut inner = BTreeMap::new();
        for a in DriftAxis::ALL {
            inner.insert(*a, per_axis_bps);
        }
        outer.insert(*c, inner);
    }
    outer
}

fn hard_ceiling_default() -> BTreeSet<CapabilityClass> {
    let mut s = BTreeSet::new();
    for c in CapabilityClass::IMPLICIT_HARD_CEILING {
        s.insert(*c);
    }
    s
}

impl DriftGuardConfig {
    /// Conservative preset — low tolerance, cliff-slash on shortfall, warn
    /// threshold at 100 bps, deny at 2_000 bps.
    pub fn conservative() -> Self {
        Self {
            k_multiplier_bps: fill_uniform(20_000),
            axis_weights: default_axis_weights(1428), // ~10_000 / 7 axes
            warn_threshold_bps: fill_uniform(100),
            bond_threshold_bps: fill_uniform(500),
            deny_threshold_bps: fill_uniform(2_000),
            bond_slash_curve: fill_uniform(SlashCurve::Cliff { grace_bps: 250 }),
            min_bond_units: fill_uniform(10_000_000),
            max_bond_units: fill_uniform(10_000_000_000),
            premium_bps: fill_uniform(100),
            realized_window_epochs: 128,
            hard_ceiling_axes: hard_ceiling_default(),
            market_ema_alpha_bps: 500,
            sybil_bond_scaling: fill_uniform(5_000),
            profile: ProfileLabel::Conservative,
        }
    }

    /// Balanced preset — the zero-config default. Linear slash, warn at
    /// 500 bps, bond at 2_000, deny at 5_000. Hard-ceilings remain enforced.
    pub fn balanced() -> Self {
        Self {
            k_multiplier_bps: fill_uniform(15_000),
            axis_weights: default_axis_weights(1428),
            warn_threshold_bps: fill_uniform(500),
            bond_threshold_bps: fill_uniform(2_000),
            deny_threshold_bps: fill_uniform(5_000),
            bond_slash_curve: fill_uniform(SlashCurve::Linear),
            min_bond_units: fill_uniform(1_000_000),
            max_bond_units: fill_uniform(100_000_000_000),
            premium_bps: fill_uniform(200),
            realized_window_epochs: 256,
            hard_ceiling_axes: hard_ceiling_default(),
            market_ema_alpha_bps: 1_000,
            sybil_bond_scaling: fill_uniform(2_500),
            profile: ProfileLabel::Balanced,
        }
    }

    /// Exploratory preset — high tolerance, quadratic slash (shortfall costs
    /// scale fast), warn at 1_000 bps, deny at 7_500 bps.
    pub fn exploratory() -> Self {
        Self {
            k_multiplier_bps: fill_uniform(12_000),
            axis_weights: default_axis_weights(1428),
            warn_threshold_bps: fill_uniform(1_000),
            bond_threshold_bps: fill_uniform(3_000),
            deny_threshold_bps: fill_uniform(7_500),
            bond_slash_curve: fill_uniform(SlashCurve::Quadratic),
            min_bond_units: fill_uniform(500_000),
            max_bond_units: fill_uniform(500_000_000_000),
            premium_bps: fill_uniform(500),
            realized_window_epochs: 512,
            hard_ceiling_axes: hard_ceiling_default(),
            market_ema_alpha_bps: 2_000,
            sybil_bond_scaling: fill_uniform(1_000),
            profile: ProfileLabel::Exploratory,
        }
    }

    /// Research preset — maximal tolerance, cubic slash (catastrophic
    /// overruns become catastrophic cost), warn at 2_500 bps, deny at
    /// 9_000 bps. Hard-ceilings still enforced.
    pub fn research() -> Self {
        Self {
            k_multiplier_bps: fill_uniform(10_000),
            axis_weights: default_axis_weights(1428),
            warn_threshold_bps: fill_uniform(2_500),
            bond_threshold_bps: fill_uniform(5_000),
            deny_threshold_bps: fill_uniform(9_000),
            bond_slash_curve: fill_uniform(SlashCurve::Cubic),
            min_bond_units: fill_uniform(100_000),
            max_bond_units: fill_uniform(1_000_000_000_000),
            premium_bps: fill_uniform(1_000),
            realized_window_epochs: 1_024,
            hard_ceiling_axes: hard_ceiling_default(),
            market_ema_alpha_bps: 3_000,
            sybil_bond_scaling: fill_uniform(500),
            profile: ProfileLabel::Research,
        }
    }

    /// Load the preset matching a profile label. Used by `set-profile` tune.
    pub fn from_profile(label: ProfileLabel) -> Self {
        match label {
            ProfileLabel::Conservative => Self::conservative(),
            ProfileLabel::Balanced => Self::balanced(),
            ProfileLabel::Exploratory => Self::exploratory(),
            ProfileLabel::Research => Self::research(),
        }
    }

    /// Validate every invariant. Fail-closed: missing per-class entries are an
    /// error (every `CapabilityClass::ALL` entry must be present).
    pub fn validate(&self) -> Result<(), DriftGuardConfigError> {
        if self.realized_window_epochs == 0 {
            return Err(DriftGuardConfigError::ZeroRealizedWindow);
        }
        if self.market_ema_alpha_bps > MAX_EMA_ALPHA_BPS {
            return Err(DriftGuardConfigError::EmaAlphaOutOfRange {
                got: self.market_ema_alpha_bps,
            });
        }
        for c in CapabilityClass::ALL {
            let class = *c;
            let k = *self.k_multiplier_bps.get(&class).ok_or(
                DriftGuardConfigError::MissingClassEntry {
                    class,
                    field: "k_multiplier_bps",
                },
            )?;
            if k < MIN_K_BPS {
                return Err(DriftGuardConfigError::KMultiplierBelowFloor { class, got: k });
            }
            if k > MAX_K_BPS {
                return Err(DriftGuardConfigError::KMultiplierAboveCeiling { class, got: k });
            }

            let warn = *self.warn_threshold_bps.get(&class).ok_or(
                DriftGuardConfigError::MissingClassEntry {
                    class,
                    field: "warn_threshold_bps",
                },
            )?;
            let bond = *self.bond_threshold_bps.get(&class).ok_or(
                DriftGuardConfigError::MissingClassEntry {
                    class,
                    field: "bond_threshold_bps",
                },
            )?;
            let deny = *self.deny_threshold_bps.get(&class).ok_or(
                DriftGuardConfigError::MissingClassEntry {
                    class,
                    field: "deny_threshold_bps",
                },
            )?;
            for (field, v) in [
                ("warn_threshold_bps", warn),
                ("bond_threshold_bps", bond),
                ("deny_threshold_bps", deny),
            ] {
                if v > MAX_THRESHOLD_BPS {
                    let _ = field;
                    return Err(DriftGuardConfigError::ThresholdOutOfRange { class, got: v });
                }
            }
            if !(warn < bond && bond < deny) {
                return Err(DriftGuardConfigError::ThresholdOrdering {
                    class,
                    warn,
                    bond,
                    deny,
                });
            }

            let _ = self.bond_slash_curve.get(&class).ok_or(
                DriftGuardConfigError::MissingClassEntry {
                    class,
                    field: "bond_slash_curve",
                },
            )?;

            let min_b = *self.min_bond_units.get(&class).ok_or(
                DriftGuardConfigError::MissingClassEntry {
                    class,
                    field: "min_bond_units",
                },
            )?;
            let max_b = *self.max_bond_units.get(&class).ok_or(
                DriftGuardConfigError::MissingClassEntry {
                    class,
                    field: "max_bond_units",
                },
            )?;
            if min_b > max_b {
                return Err(DriftGuardConfigError::BondRangeInverted {
                    class,
                    min: min_b,
                    max: max_b,
                });
            }

            let premium =
                *self
                    .premium_bps
                    .get(&class)
                    .ok_or(DriftGuardConfigError::MissingClassEntry {
                        class,
                        field: "premium_bps",
                    })?;
            if premium > MAX_PREMIUM_BPS {
                return Err(DriftGuardConfigError::PremiumOutOfRange {
                    class,
                    got: premium,
                });
            }

            let _ = self.sybil_bond_scaling.get(&class).ok_or(
                DriftGuardConfigError::MissingClassEntry {
                    class,
                    field: "sybil_bond_scaling",
                },
            )?;

            let axes =
                self.axis_weights
                    .get(&class)
                    .ok_or(DriftGuardConfigError::MissingClassEntry {
                        class,
                        field: "axis_weights",
                    })?;
            for a in DriftAxis::ALL {
                let _ = axes
                    .get(a)
                    .ok_or(DriftGuardConfigError::MissingClassEntry {
                        class,
                        field: "axis_weights[axis]",
                    })?;
            }
        }
        // Implicit hard-ceiling classes must be present in the set.
        for c in CapabilityClass::IMPLICIT_HARD_CEILING {
            if !self.hard_ceiling_axes.contains(c) {
                return Err(DriftGuardConfigError::HardCeilingRemoved { class: *c });
            }
        }
        Ok(())
    }

    /// Merge a child scope config into this (parent). Tightening-only:
    /// child may raise bond thresholds, lower warn thresholds, add to
    /// `hard_ceiling_axes`; never the reverse. Returns `AttenuationViolation`
    /// if any field widens.
    pub fn merge_scoped(&self, child: &Self) -> Result<Self, DriftGuardConfigError> {
        let mut out = self.clone();

        for c in CapabilityClass::ALL {
            let class = *c;
            let parent_warn = self.warn_threshold_bps.get(&class).copied().unwrap_or(0);
            let child_warn = child
                .warn_threshold_bps
                .get(&class)
                .copied()
                .unwrap_or(parent_warn);
            if child_warn > parent_warn {
                return Err(DriftGuardConfigError::AttenuationViolation {
                    field: "warn_threshold_bps",
                    class,
                    child: child_warn.to_string(),
                    parent: parent_warn.to_string(),
                });
            }
            out.warn_threshold_bps.insert(class, child_warn);

            let parent_bond = self
                .bond_threshold_bps
                .get(&class)
                .copied()
                .unwrap_or(u32::MAX);
            let child_bond = child
                .bond_threshold_bps
                .get(&class)
                .copied()
                .unwrap_or(parent_bond);
            if child_bond < parent_bond {
                return Err(DriftGuardConfigError::AttenuationViolation {
                    field: "bond_threshold_bps",
                    class,
                    child: child_bond.to_string(),
                    parent: parent_bond.to_string(),
                });
            }
            out.bond_threshold_bps.insert(class, child_bond);

            let parent_deny = self
                .deny_threshold_bps
                .get(&class)
                .copied()
                .unwrap_or(u32::MAX);
            let child_deny = child
                .deny_threshold_bps
                .get(&class)
                .copied()
                .unwrap_or(parent_deny);
            if child_deny > parent_deny {
                return Err(DriftGuardConfigError::AttenuationViolation {
                    field: "deny_threshold_bps",
                    class,
                    child: child_deny.to_string(),
                    parent: parent_deny.to_string(),
                });
            }
            out.deny_threshold_bps.insert(class, child_deny);

            let parent_k = self
                .k_multiplier_bps
                .get(&class)
                .copied()
                .unwrap_or(MIN_K_BPS);
            let child_k = child
                .k_multiplier_bps
                .get(&class)
                .copied()
                .unwrap_or(parent_k);
            if child_k < parent_k {
                return Err(DriftGuardConfigError::AttenuationViolation {
                    field: "k_multiplier_bps",
                    class,
                    child: child_k.to_string(),
                    parent: parent_k.to_string(),
                });
            }
            out.k_multiplier_bps.insert(class, child_k);
        }

        // Hard-ceiling is append-only.
        for c in &self.hard_ceiling_axes {
            if !child.hard_ceiling_axes.contains(c) {
                return Err(DriftGuardConfigError::HardCeilingRemoved { class: *c });
            }
        }
        for c in &child.hard_ceiling_axes {
            out.hard_ceiling_axes.insert(*c);
        }

        out.validate()?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_balanced() {
        let c = DriftGuardConfig::default();
        assert_eq!(c.profile, ProfileLabel::Balanced);
    }

    #[test]
    fn all_presets_validate() {
        DriftGuardConfig::conservative().validate().unwrap();
        DriftGuardConfig::balanced().validate().unwrap();
        DriftGuardConfig::exploratory().validate().unwrap();
        DriftGuardConfig::research().validate().unwrap();
    }

    #[test]
    fn hard_ceiling_classes_present_in_every_preset() {
        for preset in [
            DriftGuardConfig::conservative(),
            DriftGuardConfig::balanced(),
            DriftGuardConfig::exploratory(),
            DriftGuardConfig::research(),
        ] {
            for c in CapabilityClass::IMPLICIT_HARD_CEILING {
                assert!(preset.hard_ceiling_axes.contains(c), "missing {c:?}");
            }
        }
    }

    #[test]
    fn k_multiplier_below_floor_rejected() {
        let mut c = DriftGuardConfig::balanced();
        c.k_multiplier_bps
            .insert(CapabilityClass::Execution, MIN_K_BPS - 1);
        let err = c.validate().unwrap_err();
        assert!(matches!(
            err,
            DriftGuardConfigError::KMultiplierBelowFloor { .. }
        ));
    }

    #[test]
    fn threshold_ordering_violation_rejected() {
        let mut c = DriftGuardConfig::balanced();
        c.warn_threshold_bps
            .insert(CapabilityClass::Execution, 9_000);
        c.bond_threshold_bps
            .insert(CapabilityClass::Execution, 2_000);
        let err = c.validate().unwrap_err();
        assert!(matches!(
            err,
            DriftGuardConfigError::ThresholdOrdering { .. }
        ));
    }

    #[test]
    fn bond_range_inverted_rejected() {
        let mut c = DriftGuardConfig::balanced();
        c.min_bond_units
            .insert(CapabilityClass::Execution, 100_000_000_000);
        c.max_bond_units.insert(CapabilityClass::Execution, 1_000);
        let err = c.validate().unwrap_err();
        assert!(matches!(
            err,
            DriftGuardConfigError::BondRangeInverted { .. }
        ));
    }

    #[test]
    fn zero_realized_window_rejected() {
        let mut c = DriftGuardConfig::balanced();
        c.realized_window_epochs = 0;
        let err = c.validate().unwrap_err();
        assert!(matches!(err, DriftGuardConfigError::ZeroRealizedWindow));
    }

    #[test]
    fn hard_ceiling_removal_rejected() {
        let mut c = DriftGuardConfig::balanced();
        c.hard_ceiling_axes.remove(&CapabilityClass::Custody);
        let err = c.validate().unwrap_err();
        assert!(matches!(
            err,
            DriftGuardConfigError::HardCeilingRemoved {
                class: CapabilityClass::Custody
            }
        ));
    }

    #[test]
    fn merge_scoped_tightening_allowed() {
        let parent = DriftGuardConfig::balanced();
        let mut child = parent.clone();
        // Child tightens: warn lower, bond higher, deny lower.
        child
            .warn_threshold_bps
            .insert(CapabilityClass::Execution, 100);
        child
            .bond_threshold_bps
            .insert(CapabilityClass::Execution, 3_000);
        child
            .deny_threshold_bps
            .insert(CapabilityClass::Execution, 4_000);
        let merged = parent.merge_scoped(&child).unwrap();
        assert_eq!(merged.warn_threshold_bps[&CapabilityClass::Execution], 100);
        assert_eq!(
            merged.bond_threshold_bps[&CapabilityClass::Execution],
            3_000
        );
        assert_eq!(
            merged.deny_threshold_bps[&CapabilityClass::Execution],
            4_000
        );
    }

    #[test]
    fn merge_scoped_widening_warn_rejected() {
        let parent = DriftGuardConfig::balanced();
        let mut child = parent.clone();
        // Child widens: warn higher than parent → rejected.
        child
            .warn_threshold_bps
            .insert(CapabilityClass::Execution, 9_000);
        let err = parent.merge_scoped(&child).unwrap_err();
        assert!(matches!(
            err,
            DriftGuardConfigError::AttenuationViolation {
                field: "warn_threshold_bps",
                ..
            }
        ));
    }

    #[test]
    fn merge_scoped_widening_bond_rejected() {
        let parent = DriftGuardConfig::balanced();
        let mut child = parent.clone();
        // Child widens: bond below parent → rejected.
        child
            .bond_threshold_bps
            .insert(CapabilityClass::Execution, 10);
        let err = parent.merge_scoped(&child).unwrap_err();
        assert!(matches!(
            err,
            DriftGuardConfigError::AttenuationViolation {
                field: "bond_threshold_bps",
                ..
            }
        ));
    }

    #[test]
    fn merge_scoped_hard_ceiling_removal_rejected() {
        let parent = DriftGuardConfig::balanced();
        let mut child = parent.clone();
        child.hard_ceiling_axes.remove(&CapabilityClass::Custody);
        let err = parent.merge_scoped(&child).unwrap_err();
        assert!(matches!(
            err,
            DriftGuardConfigError::HardCeilingRemoved { .. }
        ));
    }

    #[test]
    fn merge_scoped_hard_ceiling_add_allowed() {
        let parent = DriftGuardConfig::balanced();
        let mut child = parent.clone();
        child.hard_ceiling_axes.insert(CapabilityClass::Settlement);
        let merged = parent.merge_scoped(&child).unwrap();
        assert!(merged
            .hard_ceiling_axes
            .contains(&CapabilityClass::Settlement));
    }

    #[test]
    fn slash_curve_linear_slash_equals_shortfall() {
        assert_eq!(SlashCurve::Linear.slash_bps(3_000), 3_000);
        assert_eq!(SlashCurve::Linear.slash_bps(10_000), 10_000);
        assert_eq!(SlashCurve::Linear.slash_bps(15_000), 10_000);
    }

    #[test]
    fn slash_curve_quadratic_grows_faster() {
        // 3_000 bps shortfall → 9_000_000 / 10_000 = 900 bps slash.
        assert_eq!(SlashCurve::Quadratic.slash_bps(3_000), 900);
        assert_eq!(SlashCurve::Quadratic.slash_bps(10_000), 10_000);
    }

    #[test]
    fn slash_curve_cubic_grows_fastest() {
        // 5_000 bps shortfall → (25_000_000 / 10_000) * 5_000 / 10_000 = 2500 * 5000 / 10000 = 1_250.
        assert_eq!(SlashCurve::Cubic.slash_bps(5_000), 1_250);
    }

    #[test]
    fn slash_curve_cliff_grace_then_full() {
        let c = SlashCurve::Cliff { grace_bps: 500 };
        assert_eq!(c.slash_bps(400), 0);
        assert_eq!(c.slash_bps(500), 0);
        assert_eq!(c.slash_bps(501), 10_000);
    }

    #[test]
    fn serde_roundtrip_balanced() {
        let c = DriftGuardConfig::balanced();
        let s = serde_json::to_string(&c).unwrap();
        let back: DriftGuardConfig = serde_json::from_str(&s).unwrap();
        back.validate().unwrap();
        assert_eq!(back.profile, ProfileLabel::Balanced);
    }

    #[test]
    fn deny_unknown_fields_on_config() {
        let bad = r#"{"profile":"balanced","unknown":true}"#;
        assert!(serde_json::from_str::<DriftGuardConfig>(bad).is_err());
    }

    #[test]
    fn from_profile_matches_constructor() {
        assert_eq!(
            DriftGuardConfig::from_profile(ProfileLabel::Conservative).profile,
            ProfileLabel::Conservative
        );
        assert_eq!(
            DriftGuardConfig::from_profile(ProfileLabel::Research).profile,
            ProfileLabel::Research
        );
    }
}
