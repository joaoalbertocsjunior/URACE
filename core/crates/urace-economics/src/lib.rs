//! Token economics constants and unit arithmetic for URACE.
//!
//! This crate is the single source of truth for `UNIT`, `MINT_MIN_SCORE_DELTA`,
//! and all UCR unit-arithmetic functions.
//! It has no ledger engine dependency — any crate can use these
//! constants without pulling the full ledger.
//!
//! `UNIT = 100_000_000` — one UCR expressed in raw base units (8 decimal places).
//! On-chain (EVM) scaling is 1:1 for now; `to_chain_units` / `from_chain_units`
//! are stubs for future 18-decimal EVM settlement.

pub mod bootstrap_subsidy;
pub mod consumption_rep;
pub mod contribution;
pub mod deprecation_trigger;
pub mod double_entry;
pub mod drift;
pub mod drift_metrics;
pub mod duties;
pub mod economic_store;
pub mod equity_veto;
pub mod fee_distribution;
pub mod funding;
pub mod mint_vesting;
pub mod multi_party_payout;
pub mod mutation_gate;
pub mod pool_scope_gate;
pub mod pool_shares;
pub mod quality_dimensions;
pub mod reconciliation;
pub mod redemption_queue;
pub mod replacement;
pub mod reserve_oracle;
pub mod score_decay;
pub mod settlement_instruction;
pub mod sub_pools;
pub mod treasury_breaker;
pub use mutation_gate::{
    uplift_grade, EvidenceGrade, MutationGate, MutationGateError, MutationReport,
};

pub mod paid_buyer_registry;
pub use paid_buyer_registry::{
    check_paid_buyer_mint_gate, FeatureHash, PaidBuyerError, PaidBuyerRegistry, UserPubkey,
};
pub mod collusion_graph;
pub use collusion_graph::{CartelFinding, CollusionError, CollusionGraph, CollusionSignal};
pub mod sunset_event;
pub use sunset_event::{
    apply_sunset_to_paid_buyers, classify_sunset, FeatureSunsetInput, SunsetConfig, SunsetError,
    SunsetEvent, SunsetReason,
};
pub mod mint_dedup;
pub use mint_dedup::{check_mint_dedup, DedupDecision, FeatureMintRegistry};
pub mod rep_conversion_guard;
pub use rep_conversion_guard::{verify_no_rep_transfer, RepTransferAttempt, RepTransferError};
pub mod scoped_rep_read;
pub use scoped_rep_read::ScopePinnedRepReader;
pub mod rep_isolation;
pub use rep_isolation::{verify_rep_isolation, RepApplication, RepIsolationError};
pub mod credit_booster;
pub use credit_booster::{compute_booster, BoosterConfig};
pub mod creator_royalty;
pub use creator_royalty::{
    compute_royalty_distribution, FragmentCreatorShare, RoyaltyAllocation, RoyaltyConfig,
    RoyaltyError,
};
pub mod dilution_floor;
pub use dilution_floor::{
    evaluate_dilution_floor, DilutionFloorConfig, DilutionFloorError, FloorStatus,
};
pub mod subsidy_cap;
pub use subsidy_cap::{evaluate_subsidy_cap, CapStatus, SubsidyCapConfig, SubsidyCapError};
pub mod relay_attestation;
pub use relay_attestation::{
    RelayAttestation, RelayAttestationError, RelayAttestationLedger, RelayCreditConfig,
};
pub mod cross_rail_duties;
pub use cross_rail_duties::{
    CrossRailDutiesError, CrossRailDutiesLedger, DutyRole, RolePerformance,
};
pub mod mode_flip_guard;
pub use mode_flip_guard::{
    classify_flip, FlipAttempt, FlipDecision, FlipDenyReason, ModeFlipConfig, ModeFlipError,
};
pub mod buyer_refund;
pub use buyer_refund::{
    classify_refund, DefectClaim, DefectGrade, RefundConfig, RefundDecision, RefundError,
};
pub mod escrow_match;
pub use escrow_match::{
    check_scope_match, DeliveredArtifact, EscrowContext, EscrowMatchError, MatchResult,
    MismatchReason,
};
pub mod vote_dampening;
pub use vote_dampening::{
    compute_damped_weights, DampedVote, DampeningConfig, DampeningError, VoteSample,
};
pub mod queue_slot_scarcity;
pub use queue_slot_scarcity::{
    allocate_slots, Allocation, AllocationReason, QueueSlotConfig, QueueSlotError, SlotRequest,
};
pub mod executor_attribution;
pub use executor_attribution::{
    grade_rank, AttributionError, EvidenceGradeTag, ExecutorAttributionLedger, PriceDeclaration,
    SelectionDecision,
};
pub mod scoped_cartel;
pub use scoped_cartel::{CollateralError, ScopeCollateralRegistry, ScopedCollusionGraph};
pub mod composed_vector;
pub use composed_vector::{
    composed_cartel_check, ComposedCartelFinding, ComposedPolicy, ComposedVectorConfig,
    ComposedVectorError,
};
pub mod verifier_reward;
pub use verifier_reward::{
    DenyReason, GradeStatus, PayoutDecision, VerifierGradeRecord, VerifierRewardConfig,
    VerifierRewardError, VerifierRewardLedger,
};
pub mod scope_policy;
pub use scope_policy::{
    apply_slash_rate, slash_rate_bps, subnet_admission_window_cap, vote_dampening_cluster_cap_bps,
    META_ONLY_CLUSTER_CAP_BPS, META_ONLY_SLASH_BPS, META_ONLY_SUBNET_CAP, REQUIRED_CLUSTER_CAP_BPS,
    REQUIRED_SLASH_BPS, REQUIRED_SUBNET_CAP,
};

pub mod cost_accounting;
pub use cost_accounting::{ClaimProjection, CostAccounting, CostSnapshot};

pub use economic_store::{EconomicStore, PoolBalanceSnapshot, StoreError};
pub use quality_dimensions::{DimensionWeights, QualityDimensions};
pub use replacement::{ChallengeOutcome, ReplacementError, ReplacementRecord, ReplacementRegistry};
pub use score_decay::{apply_decay, DecayWatcher, ScoreDecayConfig, ScoreTracker};

pub use bootstrap_subsidy::{
    BackingContext, BackingInvariantCheck, BootstrapConfig, BootstrapExitReason,
    BootstrapSubsidyLedger, SubsidyError, BOOTSTRAP_MULTIPLIER_START, MAX_CONTRIBUTIONS_PER_EPOCH,
    MAX_EPOCH_CONTRIBUTION_CAP, MIN_MEANINGFUL_SUBSIDY, MIN_QUALITY_THRESHOLD,
    RELAY_EPOCH_SUBSIDY_UNITS,
};
pub use consumption_rep::{ConsumptionRepError, ConsumptionRepLedger, CONSUMPTION_REP_BASE};
pub use double_entry::{Account, AccountType, DoubleEntryLedger, LedgerEntry, LedgerError};
pub use drift::{
    BondState, DriftBond, DriftBondError, DriftBondLedger, DriftMarket,
    DriftOutcome as DriftBondOutcome,
};
pub use drift_metrics::{
    BpsHistogram, BpsHistogramSnapshot, DriftMetrics, DriftMetricsSnapshot, MetricCounter,
    BUCKET_COUNT, BUCKET_UPPER_BPS,
};
pub use duties::{
    check_contributor_not_verifier, check_funder_not_authorizer,
    check_verifier_not_attributing_own, ClaimStatus, ContributionClaim, ContributionError,
    DutiesError,
};
pub use fee_distribution::{distribute_borrow_fee, FeeDistribution};
pub use funding::{EntitlementFundingSource, FundingError, FundingRegistry, FundingSource};
pub use mint_vesting::{MintVestingLedger, VestingError, VestingPosition};
pub use multi_party_payout::{
    check_no_self_approval, compute_splits, settle as settle_multi_party, validate_weights, Payout,
    PayoutError, PayoutIdempotencyLedger, PayoutOpKey, Weight, BPS_FULL,
};
pub use pool_shares::{
    PoolShare, PoolShareRegistry, ShareError, EPOCHS_PER_YEAR, GENESIS_FLOOR_APY_BPS,
    STANDARD_FLOOR_APY_BPS,
};
pub use reconciliation::{Dispute, DisputeStatus, ReconciliationError, ReconciliationRegistry};
pub use redemption_queue::{QueueError, RedemptionQueue, RedemptionRequest, RedemptionTranche};
pub use reserve_oracle::{BookkeepingReserveOracle, ReserveOracle, ReserveOracleError};
pub use settlement_instruction::{
    InternalSettlementAdapter, SettlementAdapter, SettlementInstruction, SettlementRail,
    SettlementStatus,
};
pub use sub_pools::{SubPool, SubPoolRegistry, YieldPayoutResult};
pub use treasury_breaker::{EpochFlowSample, TreasuryBreaker, TreasuryBreakerState};
// contribution re-exports the same types as duties for the ECO-SPEC-3 namespace.
pub use contribution::{ClaimStatus as ContributionClaimStatus, ContributionClaim as Contribution};

use thiserror::Error;

// ── EconomicEntitlement ───────────────────────────────────────────────────────

/// Reason a contributor received an economic entitlement.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum EntitlementReason {
    ContributionReward { score_delta: i64 },
    RelayFee { task_id: String },
    BootstrapReward { new_peer_id: String },
    GovernanceReward,
    Other(String),
}

/// An economic entitlement record — replaces direct UCR token minting.
///
/// Entitlements are issued when `score_delta > 0`; settlement via external
/// adapters converts them into actual value transfer on the chosen rail.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EconomicEntitlement {
    pub entitlement_id: String,
    pub account_id: String,
    /// Internal UCR accounting units (10^8 scale).
    pub amount_units: u64,
    pub reason: EntitlementReason,
    pub epoch: u64,
    pub authority_ref: String,
    pub created_at_ms: u64,
    // ── Earnings trace (PR-J) ─────────────────────────────────────────────────
    /// Proof or borrow reference that generated this entitlement (for per-borrow attribution).
    #[serde(default)]
    pub borrow_ref: Option<String>,
    /// Borrow price (in UCR base units) at the time this entitlement was created.
    #[serde(default)]
    pub borrow_price_ucr_at_creation: u64,
    /// Lightning sats per UCR base unit at creation time (snapshot of peg rate).
    #[serde(default)]
    pub peg_rate_at_creation: u64,
}

impl EconomicEntitlement {
    pub fn new(
        account_id: impl Into<String>,
        amount_units: u64,
        reason: EntitlementReason,
        epoch: u64,
        authority_ref: impl Into<String>,
    ) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Self {
            entitlement_id: uuid::Uuid::now_v7().to_string(),
            account_id: account_id.into(),
            amount_units,
            reason,
            epoch,
            authority_ref: authority_ref.into(),
            created_at_ms: now,
            borrow_ref: None,
            borrow_price_ucr_at_creation: 0,
            peg_rate_at_creation: 0,
        }
    }

    /// Create an entitlement with borrow-traceability fields populated.
    #[allow(clippy::too_many_arguments)]
    pub fn with_borrow_trace(
        account_id: impl Into<String>,
        amount_units: u64,
        reason: EntitlementReason,
        epoch: u64,
        authority_ref: impl Into<String>,
        borrow_ref: impl Into<String>,
        borrow_price_ucr: u64,
        peg_rate: u64,
    ) -> Self {
        let mut e = Self::new(account_id, amount_units, reason, epoch, authority_ref);
        e.borrow_ref = Some(borrow_ref.into());
        e.borrow_price_ucr_at_creation = borrow_price_ucr;
        e.peg_rate_at_creation = peg_rate;
        e
    }
}

/// Returns `Some(EconomicEntitlement)` when `score_delta > 0`; `None` otherwise.
/// No side effects — callers own settlement via `SettlementAdapter`.
#[allow(deprecated)]
pub fn should_reward(
    account_id: &str,
    score_delta: i64,
    baseline: i64,
    epoch: u64,
    authority_ref: &str,
) -> Option<EconomicEntitlement> {
    if score_delta <= 0 {
        return None;
    }
    let amount = score_delta
        .unsigned_abs()
        .saturating_mul(BASE_REWARD_PER_SCORE_DELTA);
    Some(EconomicEntitlement::new(
        account_id,
        amount,
        EntitlementReason::ContributionReward {
            score_delta: score_delta - baseline,
        },
        epoch,
        authority_ref,
    ))
}

/// Create an entitlement and immediately record it as outstanding in the registry.
///
/// If the pool cannot back `amount_units` at `peg_rate` the entire call fails —
/// no entitlement is created and no UCR is issued.
pub fn create_and_fund_entitlement(
    registry: &mut funding::FundingRegistry,
    peg_rate: u64,
    account_id: &str,
    amount_units: u64,
    reason: EntitlementReason,
    epoch: u64,
    authority_ref: &str,
) -> Result<EconomicEntitlement, FundingError> {
    let entitlement =
        EconomicEntitlement::new(account_id, amount_units, reason, epoch, authority_ref);
    registry.balance_entitlement(&entitlement.entitlement_id, amount_units, peg_rate)?;
    Ok(entitlement)
}

/// Returns `true` when `score_delta > MINT_MIN_SCORE_DELTA`.
///
/// # Deprecation
/// Use `should_reward` instead — it returns an `EconomicEntitlement` without
/// issuing native tokens, in line with the Wave 9 economic redesign.
#[deprecated(since = "0.9.0", note = "use `should_reward` instead")]
pub fn should_mint(score_delta: f64) -> bool {
    score_delta > MINT_MIN_SCORE_DELTA
}

/// One UCR expressed in raw base units (8 decimal places, same as `ledger_primitives.py`).
pub const UNIT: u64 = 100_000_000;

/// Base reward per unit of score delta. Governance may adjust this.
/// Default: 1 UNIT per point of score improvement.
#[deprecated(
    since = "0.11.0",
    note = "use contribution_reward() with borrow_price × volume"
)]
pub const BASE_REWARD_PER_SCORE_DELTA: u64 = UNIT;

/// Minimum `score_delta` required to trigger a mint.
///
/// Tokens are minted **only** when `score_delta > MINT_MIN_SCORE_DELTA`
/// at a quality gate pass. This is the single valid earn path.
pub const MINT_MIN_SCORE_DELTA: f64 = 0.0;

/// Network-wide UCR maximum supply (1 million UCR, in base units).
///
/// Used as the default for `log_emission_rate` / `log_emission_amount`.
/// Governance can override this by passing a different `max_supply_ucr`.
#[deprecated(
    since = "0.11.0",
    note = "use volume_scaled_supply_cap() with actual borrow volume"
)]
pub const DEFAULT_MAX_SUPPLY_UCR: u128 = 1_000_000 * UNIT as u128;

/// Contribution reward derived from borrow_price × volume × equity share × quality × rate.
///
/// All rewards are derived from actual network borrow volume — no hardcoded UCR amounts.
pub fn contribution_reward(
    borrow_price_ucr: u64,
    borrow_count: u64,
    equity_share_bps: u64,
    quality_weight: f64,
    rate: f64,
) -> u64 {
    let base = borrow_price_ucr as f64 * borrow_count as f64;
    let equity_fraction = equity_share_bps as f64 / 10_000.0;
    (base * equity_fraction * quality_weight * rate).round() as u64
}

/// Volume-scaled supply cap: cap = total_borrow_volume_ucr × cap_multiplier, capped at absolute_max.
///
/// Returns `absolute_max` when `total_borrow_volume_ucr == 0` for backward compatibility.
pub fn volume_scaled_supply_cap(
    total_borrow_volume_ucr: u64,
    cap_multiplier: f64,
    absolute_max: u128,
) -> u128 {
    if total_borrow_volume_ucr == 0 {
        return absolute_max;
    }
    let scaled = (total_borrow_volume_ucr as f64 * cap_multiplier) as u128;
    scaled.min(absolute_max)
}

// ── Logarithmic emission curve (Bittensor decay adaptation) ──────────────────

/// Compute the logarithmic emission rate for the current `total_issued_ucr`.
///
/// Returns a multiplier in [0.0, 1.0] that scales the per-epoch mint amount.
/// As issuance approaches `max_supply_ucr`, the rate approaches 0.
///
/// Formula: `max(0, 1 − log2(1 + total_issued / max_supply))`
/// - issued = 0          → rate ≈ 1.0 (full emission)
/// - issued = max_supply → rate = 0.0 (no emission)
/// - issued = max/2      → rate ≈ 0.415 (41.5% emission)
pub fn log_emission_rate(total_issued_ucr: u128, max_supply_ucr: u128) -> f64 {
    if max_supply_ucr == 0 || total_issued_ucr >= max_supply_ucr {
        return 0.0;
    }
    let progress = total_issued_ucr as f64 / max_supply_ucr as f64;
    (1.0 - (1.0 + progress).log2()).max(0.0)
}

/// Apply the logarithmic emission rate to a raw `score_delta`.
///
/// Returns the emission-adjusted UCR amount (base units, non-negative).
/// Returns 0 when `score_delta ≤ 0` to preserve the mint-only-on-positive-delta invariant.
pub fn log_emission_amount(score_delta: i64, total_issued_ucr: u128, max_supply_ucr: u128) -> i64 {
    if score_delta <= 0 {
        return 0;
    }
    let rate = log_emission_rate(total_issued_ucr, max_supply_ucr);
    (score_delta as f64 * rate).round() as i64
}

// ── Subset borrow cost model ──────────────────────────────────────────────────

/// Base rate per token for a subset borrow (in UCR base units).
///
/// The actual cost is `token_count × SUBSET_BASE_RATE_UCR_PER_TOKEN × tier_multiplier`.
/// Tier multipliers are defined in `urace-artifacts::subset` (Public=1×, Internal=2×,
/// Confidential=5×, Restricted=10×).
pub const SUBSET_BASE_RATE_UCR_PER_TOKEN: f64 = 0.001;

/// Compute the UCR borrow cost (in base units) for a subset.
///
/// # Arguments
/// - `token_count`: Number of tokens in the subset.
/// - `tier_multiplier`: From `SensitivityTier::multiplier()` (1.0–10.0).
///
/// Returns the cost in UCR base units, rounded to nearest integer.
/// Returns 0 for zero tokens or zero multiplier.
pub fn subset_borrow_cost(token_count: u64, tier_multiplier: f64) -> u64 {
    if token_count == 0 || tier_multiplier <= 0.0 {
        return 0;
    }
    let cost = token_count as f64 * SUBSET_BASE_RATE_UCR_PER_TOKEN * tier_multiplier;
    cost.round() as u64
}

/// Errors returned by unit helper functions.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum UnitsError {
    #[error("overflow: result exceeds u64::MAX")]
    Overflow,
    #[error("underflow: insufficient balance ({balance} < {amount})")]
    InsufficientFunds { balance: u64, amount: u64 },
    #[error("parse error: {0}")]
    Parse(String),
}

// ── AttestationSet — M68 quorum guard ────────────────────────────────────────

/// A set of peer attestations collected for a qualification round.
///
/// In normal (multi-node) mode the M68 guard requires ≥ 2 distinct peers.
/// In solo mode a single self-attestation is sufficient to unblock the round.
#[derive(Debug, Default, Clone)]
pub struct AttestationSet {
    /// Peer IDs that have contributed an attestation. Duplicates are ignored.
    pub attestations: Vec<String>,
}

impl AttestationSet {
    /// Create an empty attestation set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an attestation from `peer_id`.  Duplicate peer IDs are silently dropped.
    pub fn add(&mut self, peer_id: impl Into<String>) {
        let id = peer_id.into();
        if !self.attestations.contains(&id) {
            self.attestations.push(id);
        }
    }

    /// Count of distinct peers that have attested.
    pub fn distinct_peer_count(&self) -> usize {
        self.attestations.len()
    }

    /// Return `true` when the quorum requirement for the current mode is satisfied.
    ///
    /// - `solo_mode = false` (default): requires ≥ 2 distinct peers (M68 guard).
    /// - `solo_mode = true`: requires at least 1 attestation (self-attestation suffices).
    pub fn quorum_met(&self, solo_mode: bool) -> bool {
        if solo_mode {
            !self.attestations.is_empty()
        } else {
            self.distinct_peer_count() >= 2
        }
    }
}

// ── Display ──────────────────────────────────────────────────────────────────

/// Format `raw` base units as `"{whole}.{frac} UCR"` with 8 decimal places,
/// trailing zeros trimmed.
///
/// Examples:
/// ```
/// # use urace_economics::{to_display, UNIT};
/// assert_eq!(to_display(0),              "0 UCR");
/// assert_eq!(to_display(UNIT),           "1 UCR");
/// assert_eq!(to_display(UNIT / 2),       "0.5 UCR");
/// assert_eq!(to_display(150_000_000),    "1.5 UCR");
/// assert_eq!(to_display(100_000_001),    "1.00000001 UCR");
/// ```
pub fn to_display(raw: u64) -> String {
    let whole = raw / UNIT;
    let frac = raw % UNIT;
    if frac == 0 {
        format!("{whole} UCR")
    } else {
        // Build 8-digit zero-padded fraction, then trim trailing zeros.
        let frac_str = format!("{frac:08}");
        let trimmed = frac_str.trim_end_matches('0');
        format!("{whole}.{trimmed} UCR")
    }
}

/// Parse a string like `"1.5 UCR"`, `"1.5"`, `"0"`, or `"0.00000001"` into raw
/// base units.  Rejects strings whose integer part would overflow u64.
///
/// # Errors
/// Returns [`UnitsError::Parse`] for unparseable input.
/// Returns [`UnitsError::Overflow`] if the result would exceed `u64::MAX`.
pub fn from_display(s: &str) -> Result<u64, UnitsError> {
    // Strip optional " UCR" suffix (case-insensitive).
    let s = s.trim();
    let s = if let Some(stripped) = s.strip_suffix(" UCR").or_else(|| s.strip_suffix(" ucr")) {
        stripped.trim()
    } else {
        s
    };

    if let Some((whole_str, frac_str)) = s.split_once('.') {
        let whole: u64 = whole_str
            .parse()
            .map_err(|_| UnitsError::Parse(format!("invalid integer part: '{whole_str}'")))?;

        // Pad or truncate to exactly 8 decimal places.
        let frac_padded: String = if frac_str.len() <= 8 {
            format!("{frac_str:0<8}") // right-pad with zeros
        } else {
            frac_str[..8].to_string() // truncate beyond 8 decimals
        };
        let frac: u64 = frac_padded
            .parse()
            .map_err(|_| UnitsError::Parse(format!("invalid fractional part: '{frac_str}'")))?;

        // whole * UNIT + frac — check overflow at each step.
        let whole_units = whole.checked_mul(UNIT).ok_or(UnitsError::Overflow)?;
        whole_units.checked_add(frac).ok_or(UnitsError::Overflow)
    } else {
        // No decimal point — treat as whole UCR.
        let whole: u64 = s
            .parse()
            .map_err(|_| UnitsError::Parse(format!("cannot parse as integer: '{s}'")))?;
        whole.checked_mul(UNIT).ok_or(UnitsError::Overflow)
    }
}

// ── Chain unit conversion ────────────────────────────────────────────────────

/// Convert internal 8-decimal UCR units to 18-decimal EVM token units.
///
/// Multiplies by 10^10 to bridge the 10-decimal gap between UCR (8 decimals) and
/// EVM standard tokens (18 decimals). Returns `Err` only on overflow, which cannot
/// occur for any valid u64 input (u64::MAX * 10^10 < u128::MAX).
///
/// Deprecated: use `to_chain_units_with_peg` for peg-aware settlement.
#[deprecated(
    since = "0.10.0",
    note = "use to_chain_units_with_peg for peg-aware settlement"
)]
pub fn to_chain_units(raw: u64) -> Result<u128, &'static str> {
    (raw as u128)
        .checked_mul(10_u128.pow(10))
        .ok_or("overflow: value too large for 18-decimal EVM representation")
}

/// Convert 18-decimal EVM token units back to internal 8-decimal UCR units (floor division).
///
/// Deprecated: use `from_chain_units_with_peg` for peg-aware settlement.
#[deprecated(
    since = "0.10.0",
    note = "use from_chain_units_with_peg for peg-aware settlement"
)]
pub fn from_chain_units(chain: u128) -> u64 {
    (chain / 10_u128.pow(10)) as u64
}

/// Remainder after floor conversion — accumulates as dust in the EVM settlement layer.
pub fn chain_dust(chain: u128) -> u128 {
    chain % 10_u128.pow(10)
}

/// Preferred rail selector for peg-aware conversions.
///
/// Mirrors `urace_config::PegRail` without introducing a dependency on that crate
/// from within `urace-economics` (which is a leaf crate). Callers that have a
/// `PegConfig` available should convert via `PegRail::Lightning` / `PegRail::Evm`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PegRail {
    Lightning,
    Evm,
}

/// Convert UCR base units to rail-native units using the peg rate from config.
///
/// - `Lightning` rail: returns `ucr_units * peg_rate_sat_per_ucr` (satoshis).
/// - `Evm` rail: returns `ucr_units * peg_rate_stablecoin_per_ucr` (stablecoin smallest units).
///
/// Returns `Err` on u128 overflow (unreachable for any realistic peg rate and balance).
pub fn to_chain_units_with_peg(
    ucr_units: u64,
    peg_rate_sat_per_ucr: u64,
    peg_rate_stablecoin_per_ucr: u64,
    rail: PegRail,
) -> Result<u128, &'static str> {
    let rate = match rail {
        PegRail::Lightning => peg_rate_sat_per_ucr,
        PegRail::Evm => peg_rate_stablecoin_per_ucr,
    };
    (ucr_units as u128)
        .checked_mul(rate as u128)
        .ok_or("overflow: peg conversion exceeded u128::MAX")
}

/// Convert rail-native units back to UCR base units using the peg rate from config.
///
/// Floor division — any remainder is lost as dust on the rail side.
///
/// Returns 0 when `rate == 0` to prevent division by zero (a zero peg rate is a
/// misconfiguration; callers should validate the peg before calling this).
pub fn from_chain_units_with_peg(
    chain_units: u128,
    peg_rate_sat_per_ucr: u64,
    peg_rate_stablecoin_per_ucr: u64,
    rail: PegRail,
) -> u64 {
    let rate = match rail {
        PegRail::Lightning => peg_rate_sat_per_ucr,
        PegRail::Evm => peg_rate_stablecoin_per_ucr,
    } as u128;
    if rate == 0 {
        return 0;
    }
    (chain_units / rate) as u64
}

// ── Arithmetic ───────────────────────────────────────────────────────────────

/// Add `amount` to `balance`, returning the new balance.
///
/// # Errors
/// Returns [`UnitsError::Overflow`] if the result would exceed `u64::MAX`.
pub fn earn_units(balance: u64, amount: u64) -> Result<u64, UnitsError> {
    balance.checked_add(amount).ok_or(UnitsError::Overflow)
}

/// Subtract `amount` from `balance`, returning the new balance.
///
/// # Errors
/// Returns [`UnitsError::InsufficientFunds`] if `balance < amount`.
pub fn spend_units(balance: u64, amount: u64) -> Result<u64, UnitsError> {
    balance
        .checked_sub(amount)
        .ok_or(UnitsError::InsufficientFunds { balance, amount })
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // ── AttestationSet / quorum_met ───────────────────────────────────────────

    #[test]
    fn test_solo_mode_allows_self_attestation() {
        let mut set = AttestationSet::new();
        set.add("self");
        assert!(
            set.quorum_met(true),
            "1 attestation + solo_mode=true must satisfy quorum"
        );
    }

    #[test]
    fn test_non_solo_requires_two_attestations() {
        let mut set = AttestationSet::new();
        set.add("peer-a");
        assert!(
            !set.quorum_met(false),
            "1 attestation + solo_mode=false must not satisfy quorum"
        );
        set.add("peer-b");
        assert!(
            set.quorum_met(false),
            "2 distinct attestations + solo_mode=false must satisfy quorum"
        );
    }

    #[test]
    fn test_attestation_set_deduplicates_peers() {
        let mut set = AttestationSet::new();
        set.add("peer-a");
        set.add("peer-a");
        assert_eq!(set.distinct_peer_count(), 1);
        assert!(
            !set.quorum_met(false),
            "duplicate peer must not count twice"
        );
    }

    // ── should_reward ─────────────────────────────────────────────────────────

    #[test]
    fn should_reward_one_point_equals_one_unit() {
        let ent = should_reward("alice", 1, 0, 0, "auth-ref").unwrap();
        assert_eq!(ent.amount_units, UNIT); // 1 score point = 1 UNIT, not 1 base unit
    }

    #[test]
    fn should_reward_zero_or_negative_returns_none() {
        assert!(should_reward("alice", 0, 0, 0, "auth-ref").is_none());
        assert!(should_reward("alice", -3, 0, 0, "auth-ref").is_none());
    }

    #[test]
    fn should_reward_scales_with_score_delta() {
        let ent2 = should_reward("alice", 2, 0, 0, "auth-ref").unwrap();
        let ent5 = should_reward("alice", 5, 0, 0, "auth-ref").unwrap();
        assert_eq!(ent2.amount_units, 2 * UNIT);
        assert_eq!(ent5.amount_units, 5 * UNIT);
    }

    // ── MINT_MIN_SCORE_DELTA constant ────────────────────────────────────────

    #[test]
    fn mint_min_score_delta_is_zero() {
        assert_eq!(MINT_MIN_SCORE_DELTA, 0.0);
    }

    #[allow(deprecated)]
    #[test]
    fn should_reject_mint_on_negative_score_delta() {
        assert!(!should_mint(-0.1));
        assert!(!should_mint(0.0));
        assert!(should_mint(0.1));
    }

    // ── to_display ────────────────────────────────────────────────────────────

    #[test]
    fn display_zero() {
        assert_eq!(to_display(0), "0 UCR");
    }

    #[test]
    fn display_one_unit() {
        assert_eq!(to_display(UNIT), "1 UCR");
    }

    #[test]
    fn display_half_unit() {
        assert_eq!(to_display(UNIT / 2), "0.5 UCR");
    }

    #[test]
    fn display_one_and_half_units() {
        assert_eq!(to_display(150_000_000), "1.5 UCR");
    }

    #[test]
    fn display_smallest_fraction() {
        assert_eq!(to_display(1), "0.00000001 UCR");
    }

    #[test]
    fn display_large_value() {
        assert_eq!(to_display(50 * UNIT), "50 UCR");
    }

    // ── from_display ──────────────────────────────────────────────────────────

    #[test]
    fn parse_with_ucr_suffix() {
        assert_eq!(from_display("1.5 UCR"), Ok(150_000_000));
    }

    #[test]
    fn parse_without_suffix() {
        assert_eq!(from_display("1.5"), Ok(150_000_000));
    }

    #[test]
    fn parse_integer_string() {
        assert_eq!(from_display("3"), Ok(3 * UNIT));
    }

    #[test]
    fn parse_zero() {
        assert_eq!(from_display("0"), Ok(0));
    }

    #[test]
    fn parse_fractional_zero() {
        assert_eq!(from_display("0.0"), Ok(0));
    }

    #[test]
    fn parse_smallest_fraction() {
        assert_eq!(from_display("0.00000001"), Ok(1));
    }

    #[test]
    fn parse_invalid_string() {
        assert!(matches!(
            from_display("not_a_number"),
            Err(UnitsError::Parse(_))
        ));
    }

    #[test]
    fn parse_overflow_very_large_whole() {
        // u64::MAX / UNIT ≈ 184_467_440_737, so 999_999_999_999 * UNIT overflows.
        assert_eq!(from_display("999999999999 UCR"), Err(UnitsError::Overflow));
    }

    // ── Round-trip: from_display(to_display(x)) == x ──────────────────────────

    #[test]
    fn round_trip_zero() {
        assert_eq!(from_display(&to_display(0)), Ok(0));
    }

    #[test]
    fn round_trip_one() {
        assert_eq!(from_display(&to_display(1)), Ok(1));
    }

    #[test]
    fn round_trip_unit() {
        assert_eq!(from_display(&to_display(UNIT)), Ok(UNIT));
    }

    #[test]
    fn round_trip_half_unit() {
        assert_eq!(from_display(&to_display(UNIT / 2)), Ok(UNIT / 2));
    }

    #[test]
    fn round_trip_large() {
        let v = u64::MAX / 2;
        assert_eq!(from_display(&to_display(v)), Ok(v));
    }

    // ── Chain unit conversion (20-C) ─────────────────────────────────────────

    #[allow(deprecated)]
    #[test]
    fn chain_units_round_trip() {
        assert_eq!(from_chain_units(to_chain_units(UNIT).unwrap()), UNIT);
        assert_eq!(from_chain_units(to_chain_units(0).unwrap()), 0);
    }

    #[allow(deprecated)]
    #[test]
    fn to_chain_units_one_base_unit() {
        assert_eq!(to_chain_units(1).unwrap(), 10_u128.pow(10));
    }

    #[allow(deprecated)]
    #[test]
    fn from_chain_units_floor_behaviour() {
        // 10^10 - 1 is less than one full 8-decimal unit, so floor → 0.
        assert_eq!(from_chain_units(10_u128.pow(10) - 1), 0);
    }

    #[allow(deprecated)]
    #[test]
    fn to_chain_units_u64_max_does_not_overflow() {
        // u64::MAX * 10^10 ≈ 1.84e29, u128::MAX ≈ 3.4e38 — fits.
        assert!(to_chain_units(u64::MAX).is_ok());
    }

    #[test]
    fn chain_dust_one_sub_unit() {
        assert_eq!(chain_dust(10_u128.pow(10) + 1), 1);
    }

    #[test]
    fn chain_dust_zero_for_exact_unit() {
        assert_eq!(chain_dust(10_u128.pow(10)), 0);
    }

    #[allow(deprecated)]
    #[test]
    fn chain_units_round_trip_several_values() {
        for v in [0u64, 1, 100, UNIT, UNIT * 1000, u64::MAX / 2] {
            assert_eq!(from_chain_units(to_chain_units(v).unwrap()), v);
        }
    }

    // ── earn_units ────────────────────────────────────────────────────────────

    #[test]
    fn earn_normal() {
        assert_eq!(earn_units(10 * UNIT, 5 * UNIT), Ok(15 * UNIT));
    }

    #[test]
    fn earn_overflow() {
        assert_eq!(earn_units(u64::MAX, 1), Err(UnitsError::Overflow));
    }

    #[test]
    fn earn_zero_amount() {
        assert_eq!(earn_units(UNIT, 0), Ok(UNIT));
    }

    // ── spend_units ───────────────────────────────────────────────────────────

    #[test]
    fn spend_normal() {
        assert_eq!(spend_units(10 * UNIT, 3 * UNIT), Ok(7 * UNIT));
    }

    #[test]
    fn spend_exact_balance() {
        assert_eq!(spend_units(UNIT, UNIT), Ok(0));
    }

    #[test]
    fn spend_insufficient() {
        assert_eq!(
            spend_units(5 * UNIT, 10 * UNIT),
            Err(UnitsError::InsufficientFunds {
                balance: 5 * UNIT,
                amount: 10 * UNIT,
            })
        );
    }

    #[test]
    fn spend_zero_balance() {
        assert_eq!(
            spend_units(0, 1),
            Err(UnitsError::InsufficientFunds {
                balance: 0,
                amount: 1
            })
        );
    }

    // ── Subset borrow cost ────────────────────────────────────────────────────

    #[test]
    fn subset_borrow_cost_zero_tokens_is_zero() {
        assert_eq!(subset_borrow_cost(0, 1.0), 0);
    }

    #[test]
    fn subset_borrow_cost_public_tier() {
        // 1000 tokens × 0.001 × 1.0 = 1.0 → 1 base unit
        assert_eq!(subset_borrow_cost(1000, 1.0), 1);
    }

    #[test]
    fn subset_borrow_cost_restricted_tier() {
        // 1000 tokens × 0.001 × 10.0 = 10 → 10 base units
        assert_eq!(subset_borrow_cost(1000, 10.0), 10);
    }

    #[test]
    fn subset_borrow_cost_scales_with_tier() {
        // Use 10_000 tokens to ensure integer rounding is exact (10_000 × 0.001 = 10).
        let public = subset_borrow_cost(10_000, 1.0);
        let restricted = subset_borrow_cost(10_000, 10.0);
        assert_eq!(restricted, 10 * public);
    }

    // ── Logarithmic emission curve ────────────────────────────────────────────

    #[allow(deprecated)]
    #[test]
    fn emission_rate_at_zero_issuance_is_one() {
        let rate = log_emission_rate(0, DEFAULT_MAX_SUPPLY_UCR);
        assert!((rate - 1.0).abs() < 1e-10, "rate at zero issuance = {rate}");
    }

    #[allow(deprecated)]
    #[test]
    fn emission_rate_at_max_supply_is_zero() {
        let rate = log_emission_rate(DEFAULT_MAX_SUPPLY_UCR, DEFAULT_MAX_SUPPLY_UCR);
        assert_eq!(rate, 0.0, "rate at max supply must be 0.0");
    }

    #[allow(deprecated)]
    #[test]
    fn emission_rate_at_half_supply_is_between_zero_and_one() {
        let rate = log_emission_rate(DEFAULT_MAX_SUPPLY_UCR / 2, DEFAULT_MAX_SUPPLY_UCR);
        assert!(
            rate > 0.0 && rate < 1.0,
            "rate at half supply must be in (0,1), got {rate}"
        );
        // log2(1.5) ≈ 0.585 → rate ≈ 0.415
        assert!((rate - 0.415).abs() < 0.01, "expected ~0.415, got {rate}");
    }

    #[test]
    fn emission_rate_zero_max_supply_returns_zero() {
        assert_eq!(log_emission_rate(0, 0), 0.0);
    }

    #[allow(deprecated)]
    #[test]
    fn emission_amount_negative_delta_returns_zero() {
        let amt = log_emission_amount(-10, 0, DEFAULT_MAX_SUPPLY_UCR);
        assert_eq!(amt, 0, "negative score_delta must return 0");
    }

    #[allow(deprecated)]
    #[test]
    fn emission_amount_scales_by_rate() {
        // At zero issuance, rate = 1.0 → amount = score_delta.
        let amt = log_emission_amount(100, 0, DEFAULT_MAX_SUPPLY_UCR);
        assert_eq!(amt, 100, "at zero issuance, emission amount = score_delta");
    }

    #[test]
    fn emission_amount_decreases_with_issuance() {
        #[allow(deprecated)]
        let max = DEFAULT_MAX_SUPPLY_UCR;
        let amt_early = log_emission_amount(100, 0, max);
        let amt_late = log_emission_amount(100, max / 2, max);
        assert!(
            amt_late < amt_early,
            "emission must decrease as supply grows"
        );
    }

    // ── contribution_reward ───────────────────────────────────────────────────

    #[test]
    fn contribution_reward_basic() {
        // 1000 ucr × 10 borrows × 50% equity × 1.0 quality × 0.90 rate = 4500
        let r = contribution_reward(1000, 10, 5_000, 1.0, 0.90);
        assert_eq!(r, 4500);
    }

    #[test]
    fn contribution_reward_zero_borrows_is_zero() {
        assert_eq!(contribution_reward(1000, 0, 10_000, 1.0, 0.90), 0);
    }

    #[test]
    fn contribution_reward_zero_equity_is_zero() {
        assert_eq!(contribution_reward(1000, 10, 0, 1.0, 0.90), 0);
    }

    // ── volume_scaled_supply_cap ──────────────────────────────────────────────

    #[test]
    fn volume_scaled_supply_cap_zero_volume_returns_absolute_max() {
        let abs_max = 1_000_000_u128 * UNIT as u128;
        assert_eq!(volume_scaled_supply_cap(0, 10.0, abs_max), abs_max);
    }

    #[test]
    fn volume_scaled_supply_cap_scales_with_volume() {
        let abs_max = 1_000_000_u128 * UNIT as u128;
        // 500 ucr × 10.0 = 5000; well below abs_max
        let cap = volume_scaled_supply_cap(500, 10.0, abs_max);
        assert_eq!(cap, 5000);
    }

    #[test]
    fn volume_scaled_supply_cap_clamps_to_absolute_max() {
        let abs_max = 100_u128;
        // 1000 × 10.0 = 10_000 > abs_max=100 → clamp to 100
        let cap = volume_scaled_supply_cap(1_000, 10.0, abs_max);
        assert_eq!(cap, 100);
    }

    // ── Peg-aware chain unit conversion ──────────────────────────────────────

    #[test]
    fn peg_lightning_identity_rate() {
        // 1:1 peg — 100 UCR base units = 100 sats.
        let sats = to_chain_units_with_peg(100, 1, 1, PegRail::Lightning).unwrap();
        assert_eq!(sats, 100);
        let back = from_chain_units_with_peg(sats, 1, 1, PegRail::Lightning);
        assert_eq!(back, 100);
    }

    #[test]
    fn peg_lightning_custom_rate() {
        // 5 sats per UCR base unit.
        let sats = to_chain_units_with_peg(10, 5, 1, PegRail::Lightning).unwrap();
        assert_eq!(sats, 50);
        let back = from_chain_units_with_peg(50, 5, 1, PegRail::Lightning);
        assert_eq!(back, 10);
    }

    #[test]
    fn peg_evm_custom_rate() {
        // 100 stablecoin units per UCR base unit (e.g. cents).
        let stable = to_chain_units_with_peg(10, 1, 100, PegRail::Evm).unwrap();
        assert_eq!(stable, 1000);
        let back = from_chain_units_with_peg(1000, 1, 100, PegRail::Evm);
        assert_eq!(back, 10);
    }

    #[test]
    fn peg_from_zero_rate_returns_zero() {
        // Zero peg rate is a misconfiguration — must not panic, must return 0.
        let back = from_chain_units_with_peg(1000, 0, 0, PegRail::Lightning);
        assert_eq!(back, 0);
        let back_evm = from_chain_units_with_peg(1000, 0, 0, PegRail::Evm);
        assert_eq!(back_evm, 0);
    }

    #[test]
    fn peg_to_chain_units_floor_on_reverse() {
        // 7 UCR units at 3:1 rate = 21 sats; 21 → 7 exactly.
        let sats = to_chain_units_with_peg(7, 3, 1, PegRail::Lightning).unwrap();
        assert_eq!(sats, 21);
        // 22 sats / 3 = 7 (floor, 1 dust).
        let back = from_chain_units_with_peg(22, 3, 1, PegRail::Lightning);
        assert_eq!(back, 7);
    }

    // ── PR-J: earnings trace fields ───────────────────────────────────────────

    #[test]
    fn with_borrow_trace_round_trips() {
        let ent = EconomicEntitlement::with_borrow_trace(
            "alice",
            1000 * UNIT,
            EntitlementReason::GovernanceReward,
            1,
            "auth-ref",
            "borrow-id-42",
            500,
            10,
        );
        assert_eq!(ent.borrow_ref.as_deref(), Some("borrow-id-42"));
        assert_eq!(ent.borrow_price_ucr_at_creation, 500);
        assert_eq!(ent.peg_rate_at_creation, 10);
        assert_eq!(ent.amount_units, 1000 * UNIT);
    }

    #[test]
    fn new_entitlement_has_zero_borrow_trace() {
        let ent =
            EconomicEntitlement::new("bob", UNIT, EntitlementReason::GovernanceReward, 0, "auth");
        assert!(ent.borrow_ref.is_none());
        assert_eq!(ent.borrow_price_ucr_at_creation, 0);
        assert_eq!(ent.peg_rate_at_creation, 0);
    }

    #[test]
    fn real_money_equivalent_calculation() {
        // 1000 UCR base units × peg_rate=10 sats/unit = 10_000 sats.
        let ucr_units: u64 = 1000;
        let peg_rate: u64 = 10;
        let sats = ucr_units.saturating_mul(peg_rate);
        assert_eq!(sats, 10_000);
    }

    #[test]
    fn entitlement_serialises_with_borrow_fields() {
        let ent = EconomicEntitlement::with_borrow_trace(
            "carol",
            UNIT,
            EntitlementReason::GovernanceReward,
            2,
            "a",
            "borrow-99",
            200,
            5,
        );
        let json = serde_json::to_string(&ent).unwrap();
        let back: EconomicEntitlement = serde_json::from_str(&json).unwrap();
        assert_eq!(back.borrow_ref, ent.borrow_ref);
        assert_eq!(
            back.borrow_price_ucr_at_creation,
            ent.borrow_price_ucr_at_creation
        );
        assert_eq!(back.peg_rate_at_creation, ent.peg_rate_at_creation);
    }
}
