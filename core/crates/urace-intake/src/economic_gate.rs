//! Phase 0d.10 — Economic parse pricing + anti-DoS collateral bucket.
//!
//! Freeform parsing is expensive (quorum, dry-run, validator, scope check).
//! Without pricing + collateral an attacker can starve the pipeline by spamming
//! verbose or deliberately divergent prompts. This module binds two deterrents:
//!
//! 1. **Parse cost** — [`compute_parse_cost`] returns the UCR-unit price for
//!    one parse attempt, as a function of fragment count, args depth, args
//!    byte bulk, and whether the two-model quorum diverged. All arithmetic is
//!    integer `saturating_*`; no floats on the canonical path.
//!
//! 2. **Collateral bucket** — [`CollateralBucket`] tracks each peer's
//!    available / locked balance. `charge` subtracts the parse cost; `lock`
//!    reserves units pending dispatch; `release` returns them on success and
//!    `slash` burns them on fail-closed rejection. The bucket refills at a
//!    configured per-epoch rate up to a hard cap.
//!
//! Fail-closed: every error path returns a typed [`EconomicGateError`].
//! No panic on overflow — saturating arithmetic everywhere.

use std::collections::BTreeMap;

/// One UCR = `UNIT` micro-units. Mirrors `urace-ledger::UNIT` to avoid cross-crate drift.
/// This crate deliberately re-asserts the constant rather than importing so an auditor
/// can see the price scale in one glance.
pub const UNIT: u64 = 100_000_000;

/// Per-parse pricing coefficients. All values are in UCR micro-units.
#[derive(Debug, Clone)]
pub struct ParseCostConfig {
    pub base_cost_units: u64,
    pub per_fragment_units: u64,
    pub per_args_depth_units: u64,
    pub per_args_byte_units: u64,
    pub free_args_bytes: u64,
    pub divergence_penalty_units: u64,
}

impl Default for ParseCostConfig {
    fn default() -> Self {
        Self {
            base_cost_units: 1_000,
            per_fragment_units: 500,
            per_args_depth_units: 200,
            per_args_byte_units: 10,
            free_args_bytes: 256,
            divergence_penalty_units: 5_000,
        }
    }
}

/// Measured inputs taken from the parse pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsePriceInput {
    pub fragment_count: u32,
    pub max_args_depth: u32,
    pub total_args_bytes: u32,
    pub quorum_divergent: bool,
}

/// Deterministic, saturating cost calculator — caller passes integers only.
pub fn compute_parse_cost(cfg: &ParseCostConfig, input: &ParsePriceInput) -> u64 {
    let frag = cfg
        .per_fragment_units
        .saturating_mul(input.fragment_count as u64);
    let depth = cfg
        .per_args_depth_units
        .saturating_mul(input.max_args_depth as u64);
    let billable_bytes = (input.total_args_bytes as u64).saturating_sub(cfg.free_args_bytes);
    let bytes = cfg.per_args_byte_units.saturating_mul(billable_bytes);
    let diverge = if input.quorum_divergent {
        cfg.divergence_penalty_units
    } else {
        0
    };
    cfg.base_cost_units
        .saturating_add(frag)
        .saturating_add(depth)
        .saturating_add(bytes)
        .saturating_add(diverge)
}

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum EconomicGateError {
    #[error("insufficient collateral: peer='{peer}' needed={needed} available={available}")]
    InsufficientCollateral {
        peer: String,
        needed: u64,
        available: u64,
    },
    #[error("unknown intent lock id '{0}'")]
    UnknownIntentLock(String),
    #[error("duplicate intent lock id '{0}' already held")]
    DuplicateIntentLock(String),
    #[error("epoch rewind: attempted={attempted} current={current}")]
    EpochRewind { attempted: u64, current: u64 },
    #[error("slash amount {requested} exceeds locked {locked} for intent '{intent}'")]
    SlashExceedsLocked {
        intent: String,
        requested: u64,
        locked: u64,
    },
}

/// Per-peer collateral + refill state. Not thread-safe — wrap at pool level.
#[derive(Debug, Clone)]
pub struct CollateralBucket {
    peer: String,
    available: u64,
    cap: u64,
    refill_per_epoch: u64,
    current_epoch: u64,
    locks: BTreeMap<String, u64>,
}

impl CollateralBucket {
    pub fn new(
        peer: impl Into<String>,
        starting_balance: u64,
        cap: u64,
        refill_per_epoch: u64,
        initial_epoch: u64,
    ) -> Self {
        Self {
            peer: peer.into(),
            available: starting_balance.min(cap),
            cap,
            refill_per_epoch,
            current_epoch: initial_epoch,
            locks: BTreeMap::new(),
        }
    }

    pub fn peer(&self) -> &str {
        &self.peer
    }

    pub fn available(&self) -> u64 {
        self.available
    }

    pub fn locked_total(&self) -> u64 {
        self.locks.values().copied().fold(0u64, u64::saturating_add)
    }

    pub fn locked_for(&self, intent_id: &str) -> Option<u64> {
        self.locks.get(intent_id).copied()
    }

    pub fn current_epoch(&self) -> u64 {
        self.current_epoch
    }

    pub fn charge(&mut self, cost: u64) -> Result<(), EconomicGateError> {
        if self.available < cost {
            return Err(EconomicGateError::InsufficientCollateral {
                peer: self.peer.clone(),
                needed: cost,
                available: self.available,
            });
        }
        self.available = self.available.saturating_sub(cost);
        Ok(())
    }

    pub fn lock(
        &mut self,
        intent_id: impl Into<String>,
        amount: u64,
    ) -> Result<(), EconomicGateError> {
        let id = intent_id.into();
        if self.locks.contains_key(&id) {
            return Err(EconomicGateError::DuplicateIntentLock(id));
        }
        if self.available < amount {
            return Err(EconomicGateError::InsufficientCollateral {
                peer: self.peer.clone(),
                needed: amount,
                available: self.available,
            });
        }
        self.available = self.available.saturating_sub(amount);
        self.locks.insert(id, amount);
        Ok(())
    }

    pub fn release(&mut self, intent_id: &str) -> Result<u64, EconomicGateError> {
        let amount = self
            .locks
            .remove(intent_id)
            .ok_or_else(|| EconomicGateError::UnknownIntentLock(intent_id.into()))?;
        let refunded = self.available.saturating_add(amount);
        self.available = refunded.min(self.cap);
        Ok(amount)
    }

    /// Burn `amount` from the lock. Refunds any remainder back to `available`.
    pub fn slash(&mut self, intent_id: &str, amount: u64) -> Result<u64, EconomicGateError> {
        let locked = self
            .locks
            .remove(intent_id)
            .ok_or_else(|| EconomicGateError::UnknownIntentLock(intent_id.into()))?;
        if amount > locked {
            self.locks.insert(intent_id.into(), locked);
            return Err(EconomicGateError::SlashExceedsLocked {
                intent: intent_id.into(),
                requested: amount,
                locked,
            });
        }
        let remainder = locked.saturating_sub(amount);
        if remainder > 0 {
            let refund = self.available.saturating_add(remainder);
            self.available = refund.min(self.cap);
        }
        Ok(amount)
    }

    /// Advance the epoch; refill `(new_epoch - current_epoch) * refill_per_epoch` up to cap.
    pub fn advance_epoch(&mut self, new_epoch: u64) -> Result<(), EconomicGateError> {
        if new_epoch < self.current_epoch {
            return Err(EconomicGateError::EpochRewind {
                attempted: new_epoch,
                current: self.current_epoch,
            });
        }
        let delta = new_epoch.saturating_sub(self.current_epoch);
        let gained = self.refill_per_epoch.saturating_mul(delta);
        let topped = self.available.saturating_add(gained);
        self.available = topped.min(self.cap);
        self.current_epoch = new_epoch;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(frag: u32, depth: u32, bytes: u32, diverge: bool) -> ParsePriceInput {
        ParsePriceInput {
            fragment_count: frag,
            max_args_depth: depth,
            total_args_bytes: bytes,
            quorum_divergent: diverge,
        }
    }

    #[test]
    fn minimal_prompt_pays_base() {
        let cfg = ParseCostConfig::default();
        let cost = compute_parse_cost(&cfg, &input(1, 1, 0, false));
        // base + 1*per_fragment + 1*per_depth + 0*bytes = 1000 + 500 + 200 = 1700
        assert_eq!(cost, 1_700);
    }

    #[test]
    fn divergent_quorum_adds_penalty() {
        let cfg = ParseCostConfig::default();
        let without = compute_parse_cost(&cfg, &input(1, 1, 0, false));
        let with = compute_parse_cost(&cfg, &input(1, 1, 0, true));
        assert_eq!(with - without, cfg.divergence_penalty_units);
    }

    #[test]
    fn free_args_bytes_floor_applies() {
        let cfg = ParseCostConfig::default();
        let a = compute_parse_cost(&cfg, &input(1, 1, 100, false));
        let b = compute_parse_cost(&cfg, &input(1, 1, 256, false));
        assert_eq!(a, b, "bytes under the floor are free");
    }

    #[test]
    fn bytes_above_floor_billed_per_byte() {
        let cfg = ParseCostConfig::default();
        let base = compute_parse_cost(&cfg, &input(1, 1, 256, false));
        let with_10_more = compute_parse_cost(&cfg, &input(1, 1, 266, false));
        assert_eq!(with_10_more - base, 10 * cfg.per_args_byte_units);
    }

    #[test]
    fn compute_saturates_on_overflow() {
        // Force overflow by combining a near-max coefficient with a large multiplier:
        // u64::MAX / 2 * 4 would overflow a non-saturating multiply.
        let cfg = ParseCostConfig {
            base_cost_units: 0,
            per_fragment_units: u64::MAX / 2,
            per_args_depth_units: 0,
            per_args_byte_units: 0,
            free_args_bytes: 0,
            divergence_penalty_units: 0,
        };
        let huge = compute_parse_cost(&cfg, &input(4, 0, 0, false));
        assert_eq!(huge, u64::MAX, "cost must saturate rather than overflow");
    }

    #[test]
    fn charge_deducts_from_available() {
        let mut b = CollateralBucket::new("peer-a", 10_000, 100_000, 1_000, 0);
        b.charge(1_700).expect("charge");
        assert_eq!(b.available(), 8_300);
    }

    #[test]
    fn charge_fails_when_short() {
        let mut b = CollateralBucket::new("peer-a", 500, 100_000, 1_000, 0);
        let err = b.charge(1_700).unwrap_err();
        assert_eq!(
            err,
            EconomicGateError::InsufficientCollateral {
                peer: "peer-a".into(),
                needed: 1_700,
                available: 500,
            }
        );
    }

    #[test]
    fn lock_and_release_roundtrip() {
        let mut b = CollateralBucket::new("peer-a", 10_000, 100_000, 1_000, 0);
        b.lock("intent-1", 3_000).expect("lock");
        assert_eq!(b.available(), 7_000);
        assert_eq!(b.locked_total(), 3_000);
        let refunded = b.release("intent-1").expect("release");
        assert_eq!(refunded, 3_000);
        assert_eq!(b.available(), 10_000);
        assert_eq!(b.locked_total(), 0);
    }

    #[test]
    fn duplicate_lock_rejected() {
        let mut b = CollateralBucket::new("peer-a", 10_000, 100_000, 1_000, 0);
        b.lock("intent-1", 1_000).expect("ok");
        let err = b.lock("intent-1", 1_000).unwrap_err();
        assert_eq!(
            err,
            EconomicGateError::DuplicateIntentLock("intent-1".into())
        );
    }

    #[test]
    fn slash_consumes_lock_and_burns_requested() {
        let mut b = CollateralBucket::new("peer-a", 10_000, 100_000, 1_000, 0);
        b.lock("intent-1", 3_000).expect("lock");
        let burned = b.slash("intent-1", 2_000).expect("slash");
        assert_eq!(burned, 2_000);
        // Remainder (1_000) refunds to available.
        assert_eq!(b.available(), 8_000);
        assert_eq!(b.locked_total(), 0);
    }

    #[test]
    fn slash_rejects_over_locked() {
        let mut b = CollateralBucket::new("peer-a", 10_000, 100_000, 1_000, 0);
        b.lock("intent-1", 1_000).expect("lock");
        let err = b.slash("intent-1", 5_000).unwrap_err();
        assert!(matches!(err, EconomicGateError::SlashExceedsLocked { .. }));
        // Lock preserved on error.
        assert_eq!(b.locked_for("intent-1"), Some(1_000));
    }

    #[test]
    fn release_unknown_intent_errors() {
        let mut b = CollateralBucket::new("peer-a", 10_000, 100_000, 1_000, 0);
        let err = b.release("nope").unwrap_err();
        assert_eq!(err, EconomicGateError::UnknownIntentLock("nope".into()));
    }

    #[test]
    fn epoch_refills_up_to_cap() {
        let mut b = CollateralBucket::new("peer-a", 100, 10_000, 500, 0);
        b.advance_epoch(5).expect("ok");
        // 100 + 5 * 500 = 2_600
        assert_eq!(b.available(), 2_600);
        b.advance_epoch(1_000).expect("ok");
        // Saturates at cap.
        assert_eq!(b.available(), 10_000);
    }

    #[test]
    fn epoch_rewind_rejected() {
        let mut b = CollateralBucket::new("peer-a", 100, 10_000, 500, 10);
        let err = b.advance_epoch(9).unwrap_err();
        assert_eq!(
            err,
            EconomicGateError::EpochRewind {
                attempted: 9,
                current: 10,
            }
        );
    }

    #[test]
    fn starting_balance_clamped_to_cap() {
        let b = CollateralBucket::new("peer-a", 999_999, 1_000, 0, 0);
        assert_eq!(b.available(), 1_000);
    }
}
