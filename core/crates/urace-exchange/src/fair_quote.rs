//! 17-axis FairQuote model — deterministic integer-bps borrow pricing.
//!
//! Per `CLAUDE.md` project invariants and `feedback_critic_planner_discipline.md`:
//! all arithmetic on the canonical pricing path is integer (basis-points);
//! no `f64` on the quote output. Each axis emits a signed `i32` delta in basis
//! points of the base price; the total adjustment is the clamped sum of deltas
//! applied once. Linear sum keeps the model auditable and monotone per axis.
//!
//! Axes (17):
//!  1. evidence grade (E0..E5)
//!  2. composition depth (DAG layers)
//!  3. economy scope (local / p2p / hybrid)
//!  4. settlement rail (EVM USDC primary / Lightning bulk)
//!  5. relay hops (N; fee = 3%/N per hop)
//!  6. mint vesting phase (unvested proportion)
//!  7. bootstrap subsidy phase
//!  8. drift bond state (bonded / slashed / released)
//!  9. anti-manipulation floor applied
//! 10. executor-median ceiling applied
//! 11. burn-on-redemption supply delta (signed)
//! 12. peg-rate drift (bps)
//! 13. equity holder weight concentration
//! 14. dust redistribution contribution
//! 15. sybil weight (admission weight)
//! 16. deprecation state
//! 17. time-of-quote vs time-of-settle delta (epochs)

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Schema version for `FairQuote`; bump on breaking change.
pub const FAIR_QUOTE_SCHEMA_VERSION: u32 = 1;

/// Full basis-point scale: 10_000 bps = 1.0×.
pub const BPS_SCALE: i32 = 10_000;

/// Clamped adjustment band on the aggregate delta (−50% .. +100%).
pub const MIN_TOTAL_DELTA_BPS: i32 = -5_000;
pub const MAX_TOTAL_DELTA_BPS: i32 = 10_000;

/// Per-axis hard band to prevent any single axis from dominating.
pub const MIN_AXIS_DELTA_BPS: i32 = -2_000;
pub const MAX_AXIS_DELTA_BPS: i32 = 4_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EvidenceGrade {
    E0,
    E1,
    E2,
    E3,
    E4,
    E5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EconomyScope {
    LocalOnly,
    P2POnly,
    Hybrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettlementRail {
    EvmUsdc,
    LightningBulk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubsidyPhase {
    PreBootstrap,
    PhaseIn,
    SteadyState,
    PhaseOut,
    Expired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriftBondState {
    Unbonded,
    Bonded,
    Slashed,
    Released,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeprecationState {
    Active,
    Soft,
    Force,
}

/// Caller-supplied axis context used by a ledger to build a `FairQuote`
/// from a base price. The ledger fills in `base_price_ucr`, derives
/// `anti_manip_floor_applied` / `executor_median_ceiling_applied` /
/// `deprecation_state` from its own state, and copies the remaining 14
/// axes verbatim from this context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FairQuoteContext {
    pub evidence_grade: EvidenceGrade,
    pub composition_depth: u8,
    pub economy_scope: EconomyScope,
    pub settlement_rail: SettlementRail,
    pub relay_hops: u8,
    pub mint_vesting_unvested_pct: u8,
    pub subsidy_phase: SubsidyPhase,
    pub drift_bond_state: DriftBondState,
    pub burn_supply_delta_bps: i32,
    pub peg_rate_drift_bps: i32,
    pub equity_concentration_bps: u16,
    pub dust_redistribution_units: u64,
    pub sybil_weight_bps: u16,
    pub deprecation_state: DeprecationState,
    pub time_delta_epochs: u32,
}

impl Default for FairQuoteContext {
    fn default() -> Self {
        Self {
            evidence_grade: EvidenceGrade::E2,
            composition_depth: 0,
            economy_scope: EconomyScope::P2POnly,
            settlement_rail: SettlementRail::EvmUsdc,
            relay_hops: 0,
            mint_vesting_unvested_pct: 0,
            subsidy_phase: SubsidyPhase::SteadyState,
            drift_bond_state: DriftBondState::Bonded,
            burn_supply_delta_bps: 0,
            peg_rate_drift_bps: 0,
            equity_concentration_bps: 0,
            dust_redistribution_units: 0,
            sybil_weight_bps: BPS_SCALE as u16,
            deprecation_state: DeprecationState::Active,
            time_delta_epochs: 0,
        }
    }
}

/// Immutable snapshot of the 17 axes that qualify a borrow quote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FairQuote {
    pub schema_version: u32,
    pub base_price_ucr: u64,

    pub evidence_grade: EvidenceGrade,
    pub composition_depth: u8,
    pub economy_scope: EconomyScope,
    pub settlement_rail: SettlementRail,
    pub relay_hops: u8,
    pub mint_vesting_unvested_pct: u8,
    pub subsidy_phase: SubsidyPhase,
    pub drift_bond_state: DriftBondState,
    pub anti_manip_floor_applied: bool,
    pub executor_median_ceiling_applied: bool,
    pub burn_supply_delta_bps: i32,
    pub peg_rate_drift_bps: i32,
    pub equity_concentration_bps: u16,
    pub dust_redistribution_units: u64,
    pub sybil_weight_bps: u16,
    pub deprecation_state: DeprecationState,
    pub time_delta_epochs: u32,
}

#[derive(Debug, Error, PartialEq)]
pub enum FairQuoteError {
    #[error("schema version mismatch: got {0}, want {1}")]
    SchemaMismatch(u32, u32),
    #[error("mint_vesting_unvested_pct {0} > 100")]
    VestingPctOutOfRange(u8),
    #[error("equity_concentration_bps {0} > 10_000")]
    EquityConcentrationOutOfRange(u16),
    #[error("sybil_weight_bps {0} > 10_000")]
    SybilWeightOutOfRange(u16),
    #[error("deprecated feature cannot be quoted (deprecation_state = Force)")]
    DeprecatedFeature,
    #[error("base_price_ucr must be > 0")]
    ZeroBasePrice,
    #[error("peg_rate_drift_bps {0} exceeds ±{1} bound")]
    PegRateDriftOutOfBound(i32, i32),
}

impl FairQuote {
    /// Schema + range validation. Does NOT price — call `priced_ucr` after.
    pub fn validate(&self) -> Result<(), FairQuoteError> {
        if self.schema_version != FAIR_QUOTE_SCHEMA_VERSION {
            return Err(FairQuoteError::SchemaMismatch(
                self.schema_version,
                FAIR_QUOTE_SCHEMA_VERSION,
            ));
        }
        if self.base_price_ucr == 0 {
            return Err(FairQuoteError::ZeroBasePrice);
        }
        if self.mint_vesting_unvested_pct > 100 {
            return Err(FairQuoteError::VestingPctOutOfRange(
                self.mint_vesting_unvested_pct,
            ));
        }
        if self.equity_concentration_bps > BPS_SCALE as u16 {
            return Err(FairQuoteError::EquityConcentrationOutOfRange(
                self.equity_concentration_bps,
            ));
        }
        if self.sybil_weight_bps > BPS_SCALE as u16 {
            return Err(FairQuoteError::SybilWeightOutOfRange(self.sybil_weight_bps));
        }
        if matches!(self.deprecation_state, DeprecationState::Force) {
            return Err(FairQuoteError::DeprecatedFeature);
        }
        let peg_bound = 5_000;
        if self.peg_rate_drift_bps.abs() > peg_bound {
            return Err(FairQuoteError::PegRateDriftOutOfBound(
                self.peg_rate_drift_bps,
                peg_bound,
            ));
        }
        Ok(())
    }

    /// Compute each axis' signed delta in basis points of base price.
    /// Deltas are clamped to `[MIN_AXIS_DELTA_BPS, MAX_AXIS_DELTA_BPS]` per axis.
    pub fn axis_deltas(&self) -> [i32; 17] {
        let grade_delta = match self.evidence_grade {
            EvidenceGrade::E0 => -2_000, // unverified: cheap, low quality
            EvidenceGrade::E1 => -1_000,
            EvidenceGrade::E2 => 0,
            EvidenceGrade::E3 => 500,
            EvidenceGrade::E4 => 1_000,
            EvidenceGrade::E5 => 1_500,
        };
        let depth_delta = -((self.composition_depth as i32).min(10)) * 100; // −1% per layer, cap 10
        let scope_delta = match self.economy_scope {
            EconomyScope::LocalOnly => -500,
            EconomyScope::P2POnly => 0,
            EconomyScope::Hybrid => 200,
        };
        let rail_delta = match self.settlement_rail {
            SettlementRail::EvmUsdc => 0,
            SettlementRail::LightningBulk => -100, // bulk discount
        };
        let relay_delta = (self.relay_hops as i32).min(10) * 50; // +0.5% per hop surcharge
        let vesting_delta = -((self.mint_vesting_unvested_pct as i32) * 10); // up to −10% if 100% unvested
        let subsidy_delta = match self.subsidy_phase {
            SubsidyPhase::PreBootstrap => 1_000,
            SubsidyPhase::PhaseIn => 500,
            SubsidyPhase::SteadyState => 0,
            SubsidyPhase::PhaseOut => -500,
            SubsidyPhase::Expired => 0,
        };
        let drift_delta = match self.drift_bond_state {
            DriftBondState::Unbonded => 500,
            DriftBondState::Bonded => 0,
            DriftBondState::Slashed => 2_000,
            DriftBondState::Released => 100,
        };
        let floor_delta = if self.anti_manip_floor_applied {
            300
        } else {
            0
        };
        let ceiling_delta = if self.executor_median_ceiling_applied {
            -200
        } else {
            0
        };
        let burn_delta = (self.burn_supply_delta_bps / 10).clamp(-500, 500);
        let peg_delta = (self.peg_rate_drift_bps / 5).clamp(-1_000, 1_000);
        let equity_delta = (self.equity_concentration_bps as i32 / 20).min(500);
        let dust_delta = -((self.dust_redistribution_units.min(10_000) / 100) as i32);
        let sybil_delta = ((BPS_SCALE - self.sybil_weight_bps as i32) / 20).max(0);
        let deprecation_delta = match self.deprecation_state {
            DeprecationState::Active => 0,
            DeprecationState::Soft => 1_000,
            DeprecationState::Force => MAX_AXIS_DELTA_BPS,
        };
        let time_delta = (self.time_delta_epochs.min(100) as i32 / 10).clamp(0, MAX_AXIS_DELTA_BPS);

        let raw = [
            grade_delta,
            depth_delta,
            scope_delta,
            rail_delta,
            relay_delta,
            vesting_delta,
            subsidy_delta,
            drift_delta,
            floor_delta,
            ceiling_delta,
            burn_delta,
            peg_delta,
            equity_delta,
            dust_delta,
            sybil_delta,
            deprecation_delta,
            time_delta,
        ];

        let mut clamped = [0i32; 17];
        for (i, d) in raw.iter().enumerate() {
            clamped[i] = (*d).clamp(MIN_AXIS_DELTA_BPS, MAX_AXIS_DELTA_BPS);
        }
        clamped
    }

    /// Total aggregate adjustment in bps, clamped to the global band.
    pub fn total_delta_bps(&self) -> i32 {
        let sum: i32 = self.axis_deltas().iter().sum();
        sum.clamp(MIN_TOTAL_DELTA_BPS, MAX_TOTAL_DELTA_BPS)
    }

    /// Final priced quote in UCR. Deterministic integer math.
    pub fn priced_ucr(&self) -> u64 {
        let factor = BPS_SCALE + self.total_delta_bps(); // ∈ [5_000, 20_000]
                                                         // price = base × factor / 10_000 ; u128 to avoid overflow
        let p = (self.base_price_ucr as u128) * (factor as u128) / (BPS_SCALE as u128);
        p as u64
    }

    /// Quality score (0..=10_000 bps): weighted axis contributions where
    /// higher evidence grade, bonded drift, lower deprecation, lower vesting,
    /// higher sybil admission weight, longer time horizon raise the score.
    /// Strictly non-decreasing in quality-raising axes. Integer bps.
    pub fn quality_score_bps(&self) -> u32 {
        let mut s: i32 = 5_000; // neutral floor
        s += match self.evidence_grade {
            EvidenceGrade::E0 => -3_000,
            EvidenceGrade::E1 => -1_500,
            EvidenceGrade::E2 => 0,
            EvidenceGrade::E3 => 1_000,
            EvidenceGrade::E4 => 2_000,
            EvidenceGrade::E5 => 3_000,
        };
        s += match self.drift_bond_state {
            DriftBondState::Bonded => 500,
            DriftBondState::Unbonded => -500,
            DriftBondState::Slashed => -2_000,
            DriftBondState::Released => 200,
        };
        s += match self.deprecation_state {
            DeprecationState::Active => 0,
            DeprecationState::Soft => -1_500,
            DeprecationState::Force => -5_000,
        };
        s += self.sybil_weight_bps as i32 / 20;
        s -= (self.mint_vesting_unvested_pct as i32) * 10;
        s += (self.time_delta_epochs.min(100) as i32) * 5;
        s.clamp(0, BPS_SCALE) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn baseline() -> FairQuote {
        FairQuote {
            schema_version: FAIR_QUOTE_SCHEMA_VERSION,
            base_price_ucr: 100_000,
            evidence_grade: EvidenceGrade::E2,
            composition_depth: 0,
            economy_scope: EconomyScope::P2POnly,
            settlement_rail: SettlementRail::EvmUsdc,
            relay_hops: 0,
            mint_vesting_unvested_pct: 0,
            subsidy_phase: SubsidyPhase::SteadyState,
            drift_bond_state: DriftBondState::Bonded,
            anti_manip_floor_applied: false,
            executor_median_ceiling_applied: false,
            burn_supply_delta_bps: 0,
            peg_rate_drift_bps: 0,
            equity_concentration_bps: 0,
            dust_redistribution_units: 0,
            sybil_weight_bps: 10_000,
            deprecation_state: DeprecationState::Active,
            time_delta_epochs: 0,
        }
    }

    #[test]
    fn baseline_priced_equals_base() {
        let q = baseline();
        q.validate().unwrap();
        assert_eq!(q.priced_ucr(), 100_000);
    }

    #[test]
    fn higher_grade_raises_quality_not_price_below_floor() {
        let mut q = baseline();
        q.evidence_grade = EvidenceGrade::E5;
        q.validate().unwrap();
        assert!(q.quality_score_bps() > baseline().quality_score_bps());
        assert!(q.priced_ucr() >= 100_000);
    }

    #[test]
    fn deprecated_force_rejected() {
        let mut q = baseline();
        q.deprecation_state = DeprecationState::Force;
        assert_eq!(q.validate(), Err(FairQuoteError::DeprecatedFeature));
    }

    #[test]
    fn total_delta_clamped() {
        let mut q = baseline();
        q.drift_bond_state = DriftBondState::Slashed; // large positive axis
        q.subsidy_phase = SubsidyPhase::PreBootstrap;
        q.deprecation_state = DeprecationState::Soft;
        q.time_delta_epochs = 100;
        q.validate().unwrap();
        let total = q.total_delta_bps();
        assert!(total <= MAX_TOTAL_DELTA_BPS);
        assert!(total >= MIN_TOTAL_DELTA_BPS);
    }

    #[test]
    fn schema_mismatch_rejected() {
        let mut q = baseline();
        q.schema_version = 99;
        assert!(matches!(
            q.validate(),
            Err(FairQuoteError::SchemaMismatch(..))
        ));
    }
}
