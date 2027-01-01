//! `MultiPartyPayout` — split a single reward across multiple contributors.
//!
//! Pure economic engine: computes per-contributor unit shares from
//! basis-point weights, enforces separation of duties against the verifier,
//! and provides idempotency by `(op_id, epoch)`. Mint is performed by
//! `urace-ledger::acceptance_reward`; this module never touches the ledger.
//!
//! Invariants:
//! - `Σ weights == 10_000` basis points (exactly 100 %).
//! - No contributor id appears twice.
//! - Each weight ∈ (0, 10_000].
//! - No contributor is the verifier (`duties::check_contributor_not_verifier`).
//! - `settle(op_id, epoch, ...)` on the same `(op_id, epoch)` returns
//!   `AlreadySettled` — second call MUST NOT mint again.
//! - `Σ payout_units == total_units` (dust redistributed deterministically
//!   by descending weight, then lexicographic id).

use std::collections::HashSet;

use crate::duties::{check_contributor_not_verifier, DutiesError};

/// Full-weight basis points.
pub const BPS_FULL: u64 = 10_000;

/// Per-contributor weight slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weight {
    pub contributor_id: String,
    pub weight_bps: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payout {
    pub contributor_id: String,
    pub units: u128,
}

/// Idempotency key: an op_id (the work_id from acceptance) + epoch anchor.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PayoutOpKey {
    pub op_id: String,
    pub epoch: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PayoutError {
    EmptyWeights,
    DuplicateContributor(String),
    ZeroWeight(String),
    WeightSumMismatch { actual: u64, expected: u64 },
    SelfApproval(DutiesError),
    AlreadySettled(PayoutOpKey),
}

impl std::fmt::Display for PayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PayoutError::EmptyWeights => write!(f, "weight list is empty"),
            PayoutError::DuplicateContributor(id) => write!(f, "duplicate contributor {id}"),
            PayoutError::ZeroWeight(id) => write!(f, "zero weight for contributor {id}"),
            PayoutError::WeightSumMismatch { actual, expected } => {
                write!(f, "weight sum {actual} != expected {expected} bps")
            }
            PayoutError::SelfApproval(d) => write!(f, "self-approval: {d:?}"),
            PayoutError::AlreadySettled(k) => {
                write!(f, "already settled op_id={} epoch={}", k.op_id, k.epoch)
            }
        }
    }
}

impl std::error::Error for PayoutError {}

/// Validate weights: shape + sum. Returns the validated weights unchanged.
pub fn validate_weights(weights: &[Weight]) -> Result<(), PayoutError> {
    if weights.is_empty() {
        return Err(PayoutError::EmptyWeights);
    }
    let mut seen = HashSet::new();
    let mut sum: u64 = 0;
    for w in weights {
        if !seen.insert(w.contributor_id.as_str()) {
            return Err(PayoutError::DuplicateContributor(w.contributor_id.clone()));
        }
        if w.weight_bps == 0 {
            return Err(PayoutError::ZeroWeight(w.contributor_id.clone()));
        }
        sum += w.weight_bps as u64;
    }
    if sum != BPS_FULL {
        return Err(PayoutError::WeightSumMismatch {
            actual: sum,
            expected: BPS_FULL,
        });
    }
    Ok(())
}

/// Enforce separation of duties: no contributor may be the verifier.
pub fn check_no_self_approval(weights: &[Weight], verifier_id: &str) -> Result<(), PayoutError> {
    for w in weights {
        check_contributor_not_verifier(&w.contributor_id, verifier_id)
            .map_err(PayoutError::SelfApproval)?;
    }
    Ok(())
}

/// Deterministic split of `total_units` across weighted contributors.
///
/// Floor each share; redistribute dust one unit at a time in descending
/// weight order (ties broken by lexicographic contributor id) so the result
/// is byte-identical across peers.
pub fn compute_splits(total_units: u128, weights: &[Weight]) -> Result<Vec<Payout>, PayoutError> {
    validate_weights(weights)?;
    if total_units == 0 {
        return Ok(weights
            .iter()
            .map(|w| Payout {
                contributor_id: w.contributor_id.clone(),
                units: 0,
            })
            .collect());
    }

    let mut payouts: Vec<Payout> = weights
        .iter()
        .map(|w| Payout {
            contributor_id: w.contributor_id.clone(),
            units: total_units * (w.weight_bps as u128) / (BPS_FULL as u128),
        })
        .collect();

    let assigned: u128 = payouts.iter().map(|p| p.units).sum();
    let mut dust = total_units - assigned;

    if dust > 0 {
        // Dust order: descending weight, then ascending contributor id.
        let mut order: Vec<usize> = (0..weights.len()).collect();
        order.sort_by(|a, b| {
            let wa = weights[*a].weight_bps;
            let wb = weights[*b].weight_bps;
            wb.cmp(&wa)
                .then_with(|| weights[*a].contributor_id.cmp(&weights[*b].contributor_id))
        });
        let mut idx = 0;
        while dust > 0 {
            let i = order[idx % order.len()];
            payouts[i].units += 1;
            dust -= 1;
            idx += 1;
        }
    }

    Ok(payouts)
}

/// In-memory idempotency guard. Wraps `(op_id, epoch)` into a replay-safe set.
///
/// A real deployment persists this via `urace-ledger`; the engine itself
/// stays ledger-free so it can be reused inside tests + simulation.
#[derive(Debug, Default, Clone)]
pub struct PayoutIdempotencyLedger {
    settled: HashSet<PayoutOpKey>,
}

impl PayoutIdempotencyLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a `(op_id, epoch)` as settled; return `AlreadySettled` on replay.
    pub fn record(&mut self, key: PayoutOpKey) -> Result<(), PayoutError> {
        if !self.settled.insert(key.clone()) {
            return Err(PayoutError::AlreadySettled(key));
        }
        Ok(())
    }

    pub fn contains(&self, key: &PayoutOpKey) -> bool {
        self.settled.contains(key)
    }

    pub fn len(&self) -> usize {
        self.settled.len()
    }

    pub fn is_empty(&self) -> bool {
        self.settled.is_empty()
    }
}

/// Full settlement: validate weights + separation of duties + idempotency,
/// return the splits. Caller performs the actual ledger writes.
pub fn settle(
    ledger: &mut PayoutIdempotencyLedger,
    op_id: impl Into<String>,
    epoch: u64,
    verifier_id: &str,
    total_units: u128,
    weights: &[Weight],
) -> Result<Vec<Payout>, PayoutError> {
    let key = PayoutOpKey {
        op_id: op_id.into(),
        epoch,
    };
    if ledger.contains(&key) {
        return Err(PayoutError::AlreadySettled(key));
    }
    validate_weights(weights)?;
    check_no_self_approval(weights, verifier_id)?;
    let splits = compute_splits(total_units, weights)?;
    ledger.record(key)?;
    Ok(splits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(id: &str, bps: u16) -> Weight {
        Weight {
            contributor_id: id.into(),
            weight_bps: bps,
        }
    }

    #[test]
    fn full_bps_required() {
        let err = validate_weights(&[w("a", 5_000), w("b", 4_000)]).unwrap_err();
        assert_eq!(
            err,
            PayoutError::WeightSumMismatch {
                actual: 9_000,
                expected: 10_000,
            }
        );
    }

    #[test]
    fn zero_weight_rejected() {
        let err = validate_weights(&[w("a", 10_000), w("b", 0)]).unwrap_err();
        assert_eq!(err, PayoutError::ZeroWeight("b".to_string()));
    }

    #[test]
    fn duplicate_contributor_rejected() {
        let err = validate_weights(&[w("a", 5_000), w("a", 5_000)]).unwrap_err();
        assert_eq!(err, PayoutError::DuplicateContributor("a".to_string()));
    }

    #[test]
    fn empty_rejected() {
        let err = validate_weights(&[]).unwrap_err();
        assert_eq!(err, PayoutError::EmptyWeights);
    }

    #[test]
    fn split_sum_equals_total() {
        let weights = vec![w("a", 3_333), w("b", 3_333), w("c", 3_334)];
        let splits = compute_splits(1_000, &weights).unwrap();
        let s: u128 = splits.iter().map(|p| p.units).sum();
        assert_eq!(s, 1_000);
    }

    #[test]
    fn dust_deterministic() {
        // 100 units, 3-way 33/33/34 split — dust=1 to highest weight "c".
        let weights = vec![w("a", 3_333), w("b", 3_333), w("c", 3_334)];
        let splits = compute_splits(100, &weights).unwrap();
        let by_id: std::collections::HashMap<_, _> = splits
            .into_iter()
            .map(|p| (p.contributor_id, p.units))
            .collect();
        assert_eq!(by_id["c"], 34);
        assert_eq!(by_id["a"] + by_id["b"], 66);
    }

    #[test]
    fn dust_tie_broken_by_id() {
        // Equal weights → tie → id order "a" then "b".
        let weights = vec![w("b", 5_000), w("a", 5_000)];
        let splits = compute_splits(3, &weights).unwrap();
        let by_id: std::collections::HashMap<_, _> = splits
            .into_iter()
            .map(|p| (p.contributor_id, p.units))
            .collect();
        // 3 units, 50/50 floor=1+1, dust=1 → to "a" (lex first).
        assert_eq!(by_id["a"], 2);
        assert_eq!(by_id["b"], 1);
    }

    #[test]
    fn single_contributor_degenerate() {
        let weights = vec![w("solo", 10_000)];
        let splits = compute_splits(42, &weights).unwrap();
        assert_eq!(splits.len(), 1);
        assert_eq!(splits[0].units, 42);
    }

    #[test]
    fn zero_total_yields_zero_payouts() {
        let weights = vec![w("a", 5_000), w("b", 5_000)];
        let splits = compute_splits(0, &weights).unwrap();
        for p in splits {
            assert_eq!(p.units, 0);
        }
    }

    #[test]
    fn self_approval_rejected() {
        let weights = vec![w("alice", 10_000)];
        let err = check_no_self_approval(&weights, "alice").unwrap_err();
        matches!(err, PayoutError::SelfApproval(_));
    }

    #[test]
    fn verifier_disjoint_accepted() {
        let weights = vec![w("alice", 5_000), w("bob", 5_000)];
        check_no_self_approval(&weights, "carol").unwrap();
    }

    #[test]
    fn idempotency_blocks_replay() {
        let mut ledger = PayoutIdempotencyLedger::new();
        let weights = vec![w("a", 5_000), w("b", 5_000)];
        let splits = settle(&mut ledger, "op-1", 7, "v", 100, &weights).unwrap();
        assert_eq!(splits.len(), 2);
        let err = settle(&mut ledger, "op-1", 7, "v", 100, &weights).unwrap_err();
        match err {
            PayoutError::AlreadySettled(k) => {
                assert_eq!(k.op_id, "op-1");
                assert_eq!(k.epoch, 7);
            }
            other => panic!("expected AlreadySettled, got {other:?}"),
        }
    }

    #[test]
    fn idempotency_distinct_epochs_separate() {
        let mut ledger = PayoutIdempotencyLedger::new();
        let weights = vec![w("a", 10_000)];
        settle(&mut ledger, "op-X", 1, "v", 1, &weights).unwrap();
        // Same op_id, different epoch → distinct key, allowed.
        settle(&mut ledger, "op-X", 2, "v", 1, &weights).unwrap();
        assert_eq!(ledger.len(), 2);
    }

    #[test]
    fn large_total_no_overflow() {
        let weights = vec![w("a", 5_000), w("b", 5_000)];
        let huge = u128::MAX / 20_000; // safe against * 10_000.
        let splits = compute_splits(huge, &weights).unwrap();
        let s: u128 = splits.iter().map(|p| p.units).sum();
        assert_eq!(s, huge);
    }
}
