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

pub mod duties;
pub mod funding;
pub mod quality_dimensions;
pub mod reconciliation;
pub mod replacement;
pub mod score_decay;
pub mod settlement_instruction;
pub mod double_entry;
pub mod contribution;
pub mod economic_store;

pub use economic_store::{EconomicStore, StoreError};
pub use quality_dimensions::{DimensionWeights, QualityDimensions};
pub use replacement::{ChallengeOutcome, ReplacementRecord, ReplacementRegistry};
pub use score_decay::{apply_decay, ScoreDecayConfig, ScoreTracker};

pub use duties::{
    check_contributor_not_verifier, check_funder_not_authorizer,
    check_verifier_not_attributing_own, ClaimStatus, ContributionClaim, ContributionError,
    DutiesError,
};
pub use funding::{EntitlementFundingSource, FundingError, FundingRegistry, FundingSource};
pub use reconciliation::{
    Dispute, DisputeStatus, ReconciliationError, ReconciliationRegistry,
};
pub use settlement_instruction::{
    InternalSettlementAdapter, SettlementAdapter, SettlementInstruction, SettlementRail,
    SettlementStatus,
};
pub use double_entry::{Account, AccountType, DoubleEntryLedger, LedgerEntry, LedgerError};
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
        }
    }
}

/// Returns `Some(EconomicEntitlement)` when `score_delta > 0`; `None` otherwise.
/// No side effects — callers own settlement via `SettlementAdapter`.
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
    let amount = (score_delta.unsigned_abs() as u64).saturating_mul(BASE_REWARD_PER_SCORE_DELTA);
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
pub const DEFAULT_MAX_SUPPLY_UCR: u128 = 1_000_000 * UNIT as u128;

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
pub fn log_emission_amount(
    score_delta: i64,
    total_issued_ucr: u128,
    max_supply_ucr: u128,
) -> i64 {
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
pub fn to_chain_units(raw: u64) -> Result<u128, &'static str> {
    (raw as u128)
        .checked_mul(10_u128.pow(10))
        .ok_or("overflow: value too large for 18-decimal EVM representation")
}

/// Convert 18-decimal EVM token units back to internal 8-decimal UCR units (floor division).
pub fn from_chain_units(chain: u128) -> u64 {
    (chain / 10_u128.pow(10)) as u64
}

/// Remainder after floor conversion — accumulates as dust in the EVM settlement layer.
pub fn chain_dust(chain: u128) -> u128 {
    chain % 10_u128.pow(10)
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
        assert!(set.quorum_met(true), "1 attestation + solo_mode=true must satisfy quorum");
    }

    #[test]
    fn test_non_solo_requires_two_attestations() {
        let mut set = AttestationSet::new();
        set.add("peer-a");
        assert!(!set.quorum_met(false), "1 attestation + solo_mode=false must not satisfy quorum");
        set.add("peer-b");
        assert!(set.quorum_met(false), "2 distinct attestations + solo_mode=false must satisfy quorum");
    }

    #[test]
    fn test_attestation_set_deduplicates_peers() {
        let mut set = AttestationSet::new();
        set.add("peer-a");
        set.add("peer-a");
        assert_eq!(set.distinct_peer_count(), 1);
        assert!(!set.quorum_met(false), "duplicate peer must not count twice");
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

    #[test]
    fn chain_units_round_trip() {
        assert_eq!(from_chain_units(to_chain_units(UNIT).unwrap()), UNIT);
        assert_eq!(from_chain_units(to_chain_units(0).unwrap()), 0);
    }

    #[test]
    fn to_chain_units_one_base_unit() {
        assert_eq!(to_chain_units(1).unwrap(), 10_u128.pow(10));
    }

    #[test]
    fn from_chain_units_floor_behaviour() {
        // 10^10 - 1 is less than one full 8-decimal unit, so floor → 0.
        assert_eq!(from_chain_units(10_u128.pow(10) - 1), 0);
    }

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

    #[test]
    fn emission_rate_at_zero_issuance_is_one() {
        let rate = log_emission_rate(0, DEFAULT_MAX_SUPPLY_UCR);
        assert!((rate - 1.0).abs() < 1e-10, "rate at zero issuance = {rate}");
    }

    #[test]
    fn emission_rate_at_max_supply_is_zero() {
        let rate = log_emission_rate(DEFAULT_MAX_SUPPLY_UCR, DEFAULT_MAX_SUPPLY_UCR);
        assert_eq!(rate, 0.0, "rate at max supply must be 0.0");
    }

    #[test]
    fn emission_rate_at_half_supply_is_between_zero_and_one() {
        let rate = log_emission_rate(DEFAULT_MAX_SUPPLY_UCR / 2, DEFAULT_MAX_SUPPLY_UCR);
        assert!(rate > 0.0 && rate < 1.0, "rate at half supply must be in (0,1), got {rate}");
        // log2(1.5) ≈ 0.585 → rate ≈ 0.415
        assert!((rate - 0.415).abs() < 0.01, "expected ~0.415, got {rate}");
    }

    #[test]
    fn emission_rate_zero_max_supply_returns_zero() {
        assert_eq!(log_emission_rate(0, 0), 0.0);
    }

    #[test]
    fn emission_amount_negative_delta_returns_zero() {
        let amt = log_emission_amount(-10, 0, DEFAULT_MAX_SUPPLY_UCR);
        assert_eq!(amt, 0, "negative score_delta must return 0");
    }

    #[test]
    fn emission_amount_scales_by_rate() {
        // At zero issuance, rate = 1.0 → amount = score_delta.
        let amt = log_emission_amount(100, 0, DEFAULT_MAX_SUPPLY_UCR);
        assert_eq!(amt, 100, "at zero issuance, emission amount = score_delta");
    }

    #[test]
    fn emission_amount_decreases_with_issuance() {
        let amt_early = log_emission_amount(100, 0, DEFAULT_MAX_SUPPLY_UCR);
        let amt_late = log_emission_amount(100, DEFAULT_MAX_SUPPLY_UCR / 2, DEFAULT_MAX_SUPPLY_UCR);
        assert!(amt_late < amt_early, "emission must decrease as supply grows");
    }
}
