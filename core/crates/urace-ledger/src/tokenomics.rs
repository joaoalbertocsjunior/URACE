//! Token unit definition and mint rules.
//!
//! Ported from `tokenomics.py` and `token_ledger.py`.
//!
//! # Constants
//! - `UNIT = 100_000_000` — 1 UCR token in base units (satoshi model, 8 decimals)
//! - `PER_MINT_CAP` — single-transaction mint ceiling (not a balance ceiling)
//!
//! # Mint rule
//! Tokens are minted **only** when `score_delta > 0` at a quality gate pass.
//! This is the single valid earn path.
//!
//! # Lightning passthrough
//! UCR↔SAT conversion rate is 1:1 (settlement deferred to `urace-settlement`).

/// 1 token = 100_000_000 base units (8 decimal places, satoshi-style).
pub const UNIT: i64 = urace_economics::UNIT as i64;

/// Per-transaction mint ceiling (not a balance ceiling).
///
/// Clamps any single mint to prevent integer overflow in arithmetic paths.
/// Per-peer balance accumulation is unbounded; monopoly is prevented via
/// per-category feature ownership concentration limits.
pub const PER_MINT_CAP: i64 = 50_000 * UNIT;

/// Compile-time default UCR to Lightning satoshi conversion rate (1:1 passthrough).
///
/// Superseded at runtime by `PegConfig::lightning_sats_per_ucr_unit` from `urace-config`.
/// This constant is kept as a fallback for contexts without a loaded `PegConfig`.
pub const UCR_TO_SAT: i64 = 1;

/// Schema label — mirrors `token_ledger.py`'s `SCHEMA`.
pub const SCHEMA: &str = "urace-tokenomics-v1";

/// Absolute hard cap on epoch supply — governance may set a lower target but never exceed this (10 M UCR).
pub const ABSOLUTE_MAX_EPOCH_SUPPLY_CAP: i64 = 1_000_000_000_000_000;

/// Default epoch supply cap at bootstrap (0 = intentionally uncapped until governance sets a target).
pub const DEFAULT_EPOCH_SUPPLY_CAP: i64 = 0;

/// Returns `true` iff `score_delta > 0` — the **only** valid mint condition.
///
/// Called at quality gate pass. Any path that mints without a positive
/// score_delta violates the earn invariant.
pub fn mint_on_qualified_acceptance(score_delta: i64) -> bool {
    score_delta > 0
}

/// Compute the mint amount for a single qualified acceptance.
///
/// Returns the number of base units to credit, clamped to `[1, PEER_CAP]`.
/// Returns `None` (no mint) if `score_delta <= 0`.
pub fn mint_amount(score_delta: i64) -> Option<i64> {
    if score_delta <= 0 {
        return None;
    }
    // Simple 1:1 score-delta → base-unit mapping, clamped.
    let amount = score_delta.clamp(1, PER_MINT_CAP);
    Some(amount)
}

/// Compute mint amount scaled by quality score.
///
/// `quality_multiplier = clamp(quality_score / 100.0, 0.5, 2.0)`.
/// Mint amount = `max(round(score_delta * multiplier), 1)`, clamped to `PEER_CAP`.
/// Returns `None` when `score_delta <= 0`.
pub fn mint_amount_with_quality(score_delta: i64, quality_score: f64) -> Option<i64> {
    if score_delta <= 0 {
        return None;
    }
    let multiplier = (quality_score / 100.0).clamp(0.5, 2.0);
    let raw = ((score_delta as f64) * multiplier).round() as i64;
    Some(raw.clamp(1, PER_MINT_CAP))
}

// ── M68 — Cross-peer score attestation ───────────────────────────────────────

/// A set of attestations from executors that confirmed a score delta.
///
/// In P2P mode, minting requires at least two distinct peer_ids to attest
/// the result, preventing single-executor self-report from triggering minting.
/// In standalone mode, any non-empty executor_hash set is sufficient.
#[derive(Debug, Clone)]
pub struct AttestationSet {
    /// Sandbox hash from each attesting executor (non-empty = at least one executor ran).
    pub executor_hashes: Vec<String>,
    /// P2P peer IDs of the attesting executors.
    pub peer_ids: Vec<String>,
}

impl AttestationSet {
    /// Returns true when the attestation set meets P2P quorum (≥ 2 distinct peers).
    pub fn is_sufficient_for_p2p(&self) -> bool {
        let unique_peers: std::collections::HashSet<_> = self.peer_ids.iter().collect();
        unique_peers.len() >= 2
    }

    /// Returns true for standalone mode: any non-empty executor hash is sufficient.
    pub fn is_sufficient_for_standalone(&self) -> bool {
        !self.executor_hashes.is_empty()
    }
}

/// Compute the mint amount with optional P2P attestation enforcement.
///
/// - `score_delta` — the quality-gate score delta for this acceptance.
/// - `attestation` — attestation set from the execution path; `None` defaults to standalone.
/// - `is_p2p` — when `true`, requires at least 2 distinct peer attestations.
///
/// Returns `None` (no mint) when:
/// - `score_delta <= 0`, or
/// - `is_p2p` is `true` and `attestation` does not meet P2P quorum.
pub fn mint_amount_with_attestation(
    score_delta: i64,
    attestation: Option<&AttestationSet>,
    is_p2p: bool,
) -> Option<i64> {
    if score_delta <= 0 {
        return None;
    }
    if is_p2p {
        let sufficient = attestation
            .map(|a| a.is_sufficient_for_p2p())
            .unwrap_or(false);
        if !sufficient {
            return None;
        }
    }
    let amount = score_delta.clamp(1, PER_MINT_CAP);
    Some(amount)
}

// ---------------------------------------------------------------------------
// M41 — Supply schedule enforcement
// ---------------------------------------------------------------------------

/// Returns `true` if minting `amount` more UCR would not breach `epoch_cap`.
///
/// If `epoch_cap == 0` the protocol is uncapped and this always returns `true`.
pub fn within_epoch_supply_cap(epoch_minted_so_far: i64, amount: i64, epoch_cap: i64) -> bool {
    if epoch_cap == 0 {
        return true;
    }
    epoch_minted_so_far + amount <= epoch_cap
}

/// Returns `true` if the pool can back `outstanding + new_amount` UCR at `peg_rate`.
///
/// Both `within_epoch_supply_cap` and this check must pass for a mint to proceed.
/// `pool_balance * peg_rate >= outstanding + new_amount`
pub fn within_pool_backing(
    outstanding: u64,
    new_amount: u64,
    pool_balance: u64,
    peg_rate: u64,
) -> bool {
    // A zero-amount mint never violates backing — nothing new is being issued.
    if new_amount == 0 {
        return true;
    }
    let total = outstanding.saturating_add(new_amount);
    pool_balance.saturating_mul(peg_rate) >= total
}

/// Validates a governance vote to raise the epoch supply cap.
///
/// Enforces two invariants:
/// - The proposed cap must not exceed `ABSOLUTE_MAX_EPOCH_SUPPLY_CAP`.
/// - Governance may only raise the cap, never lower it (cap == 0 means uncapped;
///   any positive proposed_cap is a first-time bound, which is always allowed).
///
/// Returns `Ok(proposed_cap)` on success; `Err` with a static description otherwise.
pub fn validate_governance_cap_raise(
    current_cap: i64,
    proposed_cap: i64,
) -> Result<i64, &'static str> {
    if proposed_cap <= 0 {
        return Err("proposed cap must be positive");
    }
    if proposed_cap > ABSOLUTE_MAX_EPOCH_SUPPLY_CAP {
        return Err("proposed cap exceeds absolute ceiling");
    }
    // current_cap == 0 means previously uncapped; any positive value is a valid first bound.
    if current_cap != 0 && proposed_cap <= current_cap {
        return Err("governance may only raise the cap, not lower it");
    }
    Ok(proposed_cap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_constant() {
        assert_eq!(UNIT, 100_000_000);
    }

    #[test]
    fn per_mint_cap_constant() {
        assert_eq!(PER_MINT_CAP, 50_000 * UNIT);
    }

    #[test]
    fn mint_on_positive_delta() {
        assert!(mint_on_qualified_acceptance(1));
        assert!(mint_on_qualified_acceptance(42));
        assert!(mint_on_qualified_acceptance(i64::MAX));
    }

    #[test]
    fn no_mint_on_zero_or_negative() {
        assert!(!mint_on_qualified_acceptance(0));
        assert!(!mint_on_qualified_acceptance(-1));
        assert!(!mint_on_qualified_acceptance(i64::MIN));
    }

    #[test]
    fn mint_amount_none_for_non_positive() {
        assert!(mint_amount(0).is_none());
        assert!(mint_amount(-5).is_none());
    }

    #[test]
    fn mint_amount_positive() {
        assert_eq!(mint_amount(1), Some(1));
        assert_eq!(mint_amount(100), Some(100));
    }

    #[test]
    fn mint_amount_clamped_to_per_mint_cap() {
        assert_eq!(mint_amount(PER_MINT_CAP + 1), Some(PER_MINT_CAP));
    }

    // M41 tests

    #[test]
    fn epoch_cap_zero_always_allowed() {
        assert!(within_epoch_supply_cap(0, 1_000_000, 0));
        assert!(within_epoch_supply_cap(i64::MAX - 1, 1, 0));
    }

    #[test]
    fn epoch_cap_enforced_when_nonzero() {
        let cap = 500 * UNIT;
        // Right at the cap: allowed
        assert!(within_epoch_supply_cap(400 * UNIT, 100 * UNIT, cap));
        // One base unit over: denied
        assert!(!within_epoch_supply_cap(400 * UNIT, 100 * UNIT + 1, cap));
        // Already at cap, any further mint denied
        assert!(!within_epoch_supply_cap(cap, 1, cap));
    }

    // M68 — AttestationSet and mint_amount_with_attestation tests

    #[test]
    fn attestation_p2p_requires_two_distinct_peers() {
        let one_peer = AttestationSet {
            executor_hashes: vec!["hash-a".into()],
            peer_ids: vec!["peer-1".into()],
        };
        assert!(!one_peer.is_sufficient_for_p2p());

        let two_peers = AttestationSet {
            executor_hashes: vec!["hash-a".into(), "hash-b".into()],
            peer_ids: vec!["peer-1".into(), "peer-2".into()],
        };
        assert!(two_peers.is_sufficient_for_p2p());
    }

    #[test]
    fn attestation_p2p_deduplicates_peer_ids() {
        // Same peer_id listed twice — not sufficient.
        let dup = AttestationSet {
            executor_hashes: vec!["hash-a".into(), "hash-a".into()],
            peer_ids: vec!["peer-1".into(), "peer-1".into()],
        };
        assert!(!dup.is_sufficient_for_p2p());
    }

    #[test]
    fn attestation_standalone_requires_nonempty_hash() {
        let empty = AttestationSet {
            executor_hashes: vec![],
            peer_ids: vec![],
        };
        assert!(!empty.is_sufficient_for_standalone());

        let nonempty = AttestationSet {
            executor_hashes: vec!["hash".into()],
            peer_ids: vec![],
        };
        assert!(nonempty.is_sufficient_for_standalone());
    }

    #[test]
    fn mint_with_attestation_standalone_no_p2p_flag() {
        let att = AttestationSet {
            executor_hashes: vec!["hash".into()],
            peer_ids: vec!["peer-1".into()],
        };
        // is_p2p=false → standalone path, single peer sufficient
        assert_eq!(
            mint_amount_with_attestation(10, Some(&att), false),
            Some(10)
        );
    }

    #[test]
    fn mint_with_attestation_p2p_single_peer_blocked() {
        let att = AttestationSet {
            executor_hashes: vec!["hash".into()],
            peer_ids: vec!["peer-1".into()],
        };
        assert_eq!(mint_amount_with_attestation(10, Some(&att), true), None);
    }

    #[test]
    fn mint_with_attestation_p2p_two_peers_allowed() {
        let att = AttestationSet {
            executor_hashes: vec!["hash-a".into(), "hash-b".into()],
            peer_ids: vec!["peer-1".into(), "peer-2".into()],
        };
        assert_eq!(mint_amount_with_attestation(10, Some(&att), true), Some(10));
    }

    #[test]
    fn mint_with_attestation_none_attestation_p2p_blocked() {
        // No attestation set at all in P2P mode → blocked.
        assert_eq!(mint_amount_with_attestation(10, None, true), None);
    }

    // validate_governance_cap_raise tests

    #[test]
    fn governance_raise_first_time_bound_allowed() {
        // current_cap == 0 (uncapped) → any valid positive value accepted
        assert_eq!(validate_governance_cap_raise(0, 500 * UNIT), Ok(500 * UNIT));
    }

    #[test]
    fn governance_raise_increases_existing_cap() {
        let current = 500 * UNIT;
        assert_eq!(
            validate_governance_cap_raise(current, current + 1),
            Ok(current + 1)
        );
    }

    #[test]
    fn governance_raise_blocked_when_equal_or_lower() {
        let cap = 500 * UNIT;
        assert!(validate_governance_cap_raise(cap, cap).is_err());
        assert!(validate_governance_cap_raise(cap, cap - 1).is_err());
    }

    #[test]
    fn governance_raise_blocked_above_absolute_ceiling() {
        assert!(validate_governance_cap_raise(0, ABSOLUTE_MAX_EPOCH_SUPPLY_CAP + 1).is_err());
    }

    #[test]
    fn governance_raise_at_exact_absolute_ceiling_allowed() {
        assert_eq!(
            validate_governance_cap_raise(0, ABSOLUTE_MAX_EPOCH_SUPPLY_CAP),
            Ok(ABSOLUTE_MAX_EPOCH_SUPPLY_CAP)
        );
    }

    #[test]
    fn governance_raise_blocked_on_nonpositive_proposed() {
        assert!(validate_governance_cap_raise(0, 0).is_err());
        assert!(validate_governance_cap_raise(0, -1).is_err());
    }

    #[test]
    fn mint_with_attestation_zero_delta_always_none() {
        let att = AttestationSet {
            executor_hashes: vec!["hash-a".into(), "hash-b".into()],
            peer_ids: vec!["peer-1".into(), "peer-2".into()],
        };
        assert_eq!(mint_amount_with_attestation(0, Some(&att), true), None);
        assert_eq!(mint_amount_with_attestation(-1, Some(&att), false), None);
    }

    // ── within_pool_backing ───────────────────────────────────────────────────

    #[test]
    fn pool_backing_exact_capacity_ok() {
        // pool_balance=100, peg_rate=1 → capacity=100; outstanding=50 + new=50 = 100 → ok
        assert!(within_pool_backing(50, 50, 100, 1));
    }

    #[test]
    fn pool_backing_exceeds_capacity_fails() {
        // pool_balance=100, peg_rate=1 → capacity=100; outstanding=50 + new=51 = 101 → fail
        assert!(!within_pool_backing(50, 51, 100, 1));
    }

    #[test]
    fn pool_backing_peg_rate_scales_capacity() {
        // pool_balance=50, peg_rate=3 → capacity=150; outstanding=100 + new=50 = 150 → ok
        assert!(within_pool_backing(100, 50, 50, 3));
        // outstanding=100 + new=51 = 151 > 150 → fail
        assert!(!within_pool_backing(100, 51, 50, 3));
    }

    #[test]
    fn pool_backing_zero_pool_balance_always_fails_nonzero_mint() {
        assert!(!within_pool_backing(0, 1, 0, 100));
    }

    #[test]
    fn pool_backing_zero_new_amount_always_ok() {
        // No new mint → never violates backing
        assert!(within_pool_backing(999, 0, 0, 1));
    }
}
