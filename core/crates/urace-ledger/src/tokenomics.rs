//! Token unit definition and mint rules.
//!
//! Ported from `tokenomics.py` and `token_ledger.py`.
//!
//! # Constants
//! - `UNIT = 100_000_000` — 1 UCR token in base units (satoshi model, 8 decimals)
//! - `PEER_CAP = 50 * UNIT` — maximum balance per peer
//!
//! # Mint rule
//! Tokens are minted **only** when `score_delta > 0` at a quality gate pass.
//! This is the single valid earn path.
//!
//! # Lightning passthrough
//! UCR↔SAT conversion rate is 1:1 (settlement deferred to `urace-settlement`).

/// 1 token = 100_000_000 base units (8 decimal places, satoshi-style).
pub const UNIT: i64 = 100_000_000;

/// Maximum UCR balance per peer (50 tokens).
pub const PEER_CAP: i64 = 50 * UNIT;

/// UCR to Lightning satoshi conversion rate (1:1 passthrough).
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
    let amount = score_delta.clamp(1, PEER_CAP);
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
    Some(raw.clamp(1, PEER_CAP))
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
    let amount = score_delta.clamp(1, PEER_CAP);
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

/// Returns `true` iff crediting `amount` to a peer with `balance` would not
/// exceed `PEER_CAP`.
pub fn within_peer_cap(balance: i64, amount: i64) -> bool {
    balance + amount <= PEER_CAP
}

// ── M42 — Peer-cap cliff smoothing ───────────────────────────────────────────

/// Soft-capped mint amount with linear tapering in the top 20% of PEER_CAP.
///
/// - Below 80% of PEER_CAP: returns `requested_amount` clamped to remaining headroom.
/// - 80–100%: applies a linear taper from 100% → 50% of requested amount.
/// - At or beyond PEER_CAP: returns 0.
pub fn soft_capped_mint(balance_ucr: i64, requested_amount: i64) -> i64 {
    if balance_ucr >= PEER_CAP {
        return 0;
    }
    let headroom = PEER_CAP - balance_ucr;
    let threshold = PEER_CAP * 4 / 5; // 80%
    if balance_ucr < threshold {
        return requested_amount.min(headroom).max(0);
    }
    // In the top 20%: taper linearly from 1.0 at threshold to 0.5 at PEER_CAP.
    let top_band = (PEER_CAP - threshold) as f64; // = PEER_CAP / 5
    let pos_in_band = (balance_ucr - threshold) as f64;
    let fraction_used = (pos_in_band / top_band).min(1.0);
    let taper = (1.0 - fraction_used * 0.5).max(0.0);
    let tapered = (requested_amount as f64 * taper) as i64;
    tapered.min(headroom).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_constant() {
        assert_eq!(UNIT, 100_000_000);
    }

    #[test]
    fn peer_cap_constant() {
        assert_eq!(PEER_CAP, 50 * UNIT);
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
    fn mint_amount_clamped_to_peer_cap() {
        assert_eq!(mint_amount(PEER_CAP + 1), Some(PEER_CAP));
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

    // M42 — soft cap tests

    #[test]
    fn soft_cap_below_80_percent_full_amount() {
        // Balance at 50% of PEER_CAP — no taper
        let balance = PEER_CAP / 2;
        let result = soft_capped_mint(balance, 1_000_000);
        assert_eq!(result, 1_000_000);
    }

    #[test]
    fn soft_cap_at_90_percent_tapered() {
        // Balance at 90% — fraction_used = 0.5, taper = 0.75
        let balance = PEER_CAP * 9 / 10;
        let requested = 1_000_000i64;
        let result = soft_capped_mint(balance, requested);
        // taper = 1 - 0.5*0.5 = 0.75; tapered = 750000; headroom = PEER_CAP/10
        assert!(result > 0 && result < requested, "result {result} should be between 0 and {requested}");
        assert!(result <= PEER_CAP - balance);
    }

    #[test]
    fn soft_cap_at_100_percent_zero() {
        assert_eq!(soft_capped_mint(PEER_CAP, 1_000_000), 0);
        assert_eq!(soft_capped_mint(PEER_CAP + 1, 1_000_000), 0);
    }

    #[test]
    fn peer_cap_enforcement() {
        // Balance + amount exactly equals PEER_CAP: allowed
        assert!(within_peer_cap(0, PEER_CAP));
        // One over: denied
        assert!(!within_peer_cap(0, PEER_CAP + 1));
        assert!(!within_peer_cap(PEER_CAP, 1));
        // Zero mint always allowed (vacuously)
        assert!(within_peer_cap(PEER_CAP, 0));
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
        let empty = AttestationSet { executor_hashes: vec![], peer_ids: vec![] };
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
        assert_eq!(mint_amount_with_attestation(10, Some(&att), false), Some(10));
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

    #[test]
    fn mint_with_attestation_zero_delta_always_none() {
        let att = AttestationSet {
            executor_hashes: vec!["hash-a".into(), "hash-b".into()],
            peer_ids: vec!["peer-1".into(), "peer-2".into()],
        };
        assert_eq!(mint_amount_with_attestation(0, Some(&att), true), None);
        assert_eq!(mint_amount_with_attestation(-1, Some(&att), false), None);
    }
}
