//! Epoch-based borrow settlement: escrow at ceiling, pay at curve price.
//!
//! # Flow
//! 1. Epoch opens — `epoch_price_ucr` frozen from the curve.
//! 2. Each borrow locks `ceiling_ucr` into escrow and records a `BorrowEntry`.
//! 3. Epoch closes — settle: pay `epoch_price_ucr` to publisher, refund delta to borrower.
//!
//! # Invariant
//! For every settled borrow: `curve_price_ucr + refund_ucr == ceiling_locked_ucr`.
//! `curve_price_ucr ≤ ceiling_locked_ucr` always (curve only discounts downward).

use std::collections::HashMap;
use uuid::Uuid;

/// Duration of one epoch in seconds (1 hour).
pub const EPOCH_DURATION_SECS: u64 = 3_600;

/// Number of initial "price discovery" borrows that pay `base_price` directly.
/// After this many cumulative borrows the adaptive curve takes over.
pub const PRICE_DISCOVERY_BORROWS: u64 = 5;

#[derive(Debug, Clone)]
pub struct BorrowEntry {
    pub borrow_id: String,
    pub borrower_id: String,
    pub feature_id: String,
    pub epoch_id: u64,
    /// Frozen epoch price at time of borrow (what will be paid to publisher).
    pub epoch_price_ucr: i64,
    /// Amount locked in escrow — always >= epoch_price_ucr.
    pub ceiling_locked_ucr: i64,
    pub recorded_at_secs: u64,
}

#[derive(Debug, Clone)]
pub struct EpochState {
    pub epoch_id: u64,
    pub feature_id: String,
    /// Cumulative borrows of this feature across all prior epochs.
    pub cumulative_borrows_at_open: u64,
    /// Frozen price for this epoch (all borrows pay this).
    pub epoch_price_ucr: i64,
    /// Borrows recorded in this epoch.
    pub borrows: Vec<BorrowEntry>,
    pub open_at_secs: u64,
    pub closed: bool,
}

#[derive(Debug, Clone)]
pub struct EpochSettlement {
    pub borrow_id: String,
    pub borrower_id: String,
    pub publisher_id: String,
    /// What the publisher receives (DAG-split input — caller applies DAG weights).
    pub curve_price_ucr: i64,
    /// Returned to borrower: `ceiling_locked_ucr - curve_price_ucr`.
    pub refund_ucr: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum EpochError {
    #[error("epoch {0} not found")]
    EpochNotFound(u64),
    #[error("epoch {0} already closed")]
    AlreadyClosed(u64),
    #[error("ceiling_locked_ucr ({locked}) must be >= epoch_price_ucr ({price})")]
    InsufficientEscrow { locked: i64, price: i64 },
    #[error("feature mismatch: epoch is for '{epoch_feature}', borrow is for '{borrow_feature}'")]
    FeatureMismatch { epoch_feature: String, borrow_feature: String },
    #[error("epoch price must be positive")]
    NonPositiveEpochPrice,
}

/// In-memory epoch lifecycle manager for a single feature's borrow market.
///
/// Each feature in the P2P marketplace maintains its own `BorrowEpochLedger`.
/// The caller is responsible for:
///   - Calling `open_epoch` at epoch boundaries with the computed epoch_price.
///   - Calling `record_borrow` for each incoming borrow request.
///   - Calling `close_epoch` at epoch close to obtain settlements, then applying
///     them to the `CreditLedger` and releasing escrow.
#[derive(Debug, Default)]
pub struct BorrowEpochLedger {
    epochs: HashMap<u64, EpochState>,
    next_epoch_id: u64,
    /// Total borrows across all closed epochs (for curve input next epoch).
    pub cumulative_borrows: u64,
    /// Borrow count in the most recently closed epoch (for rate input next epoch).
    pub last_epoch_borrow_count: u64,
}

impl BorrowEpochLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Open a new epoch for `feature_id` with the given frozen price.
    ///
    /// `epoch_price_ucr` should be computed by `urace_cost::borrow_curve::epoch_price_ucr`
    /// using `self.cumulative_borrows` and the previous epoch's borrow rate.
    pub fn open_epoch(
        &mut self,
        feature_id: impl Into<String>,
        epoch_price_ucr: i64,
        now_secs: u64,
    ) -> Result<u64, EpochError> {
        if epoch_price_ucr <= 0 {
            return Err(EpochError::NonPositiveEpochPrice);
        }
        let epoch_id = self.next_epoch_id;
        self.next_epoch_id += 1;
        let state = EpochState {
            epoch_id,
            feature_id: feature_id.into(),
            cumulative_borrows_at_open: self.cumulative_borrows,
            epoch_price_ucr,
            borrows: Vec::new(),
            open_at_secs: now_secs,
            closed: false,
        };
        self.epochs.insert(epoch_id, state);
        Ok(epoch_id)
    }

    /// Record a borrow within the given epoch.
    ///
    /// `ceiling_locked_ucr` must be >= the epoch's `epoch_price_ucr` (the escrow
    /// amount). The difference will be refunded at epoch close.
    pub fn record_borrow(
        &mut self,
        epoch_id: u64,
        borrower_id: impl Into<String>,
        feature_id: impl Into<String>,
        ceiling_locked_ucr: i64,
        now_secs: u64,
    ) -> Result<BorrowEntry, EpochError> {
        let feature_id = feature_id.into();
        let epoch = self
            .epochs
            .get_mut(&epoch_id)
            .ok_or(EpochError::EpochNotFound(epoch_id))?;

        if epoch.closed {
            return Err(EpochError::AlreadyClosed(epoch_id));
        }
        if feature_id != epoch.feature_id {
            return Err(EpochError::FeatureMismatch {
                epoch_feature: epoch.feature_id.clone(),
                borrow_feature: feature_id,
            });
        }
        if ceiling_locked_ucr < epoch.epoch_price_ucr {
            return Err(EpochError::InsufficientEscrow {
                locked: ceiling_locked_ucr,
                price: epoch.epoch_price_ucr,
            });
        }

        let entry = BorrowEntry {
            borrow_id: Uuid::new_v4().to_string(),
            borrower_id: borrower_id.into(),
            feature_id,
            epoch_id,
            epoch_price_ucr: epoch.epoch_price_ucr,
            ceiling_locked_ucr,
            recorded_at_secs: now_secs,
        };
        epoch.borrows.push(entry.clone());
        Ok(entry)
    }

    /// Close `epoch_id` and produce a settlement for every borrow.
    ///
    /// Returns `Vec<EpochSettlement>` — the caller must:
    ///   1. Credit each `curve_price_ucr` to `publisher_id` via `CreditLedger::credit_batch`.
    ///   2. Refund each `refund_ucr` to `borrower_id`.
    ///   3. Release escrow entries.
    ///
    /// Updates `cumulative_borrows` and `last_epoch_borrow_count` for the next epoch.
    pub fn close_epoch(
        &mut self,
        epoch_id: u64,
        publisher_id: impl Into<String>,
    ) -> Result<Vec<EpochSettlement>, EpochError> {
        let publisher_id = publisher_id.into();
        let epoch = self
            .epochs
            .get_mut(&epoch_id)
            .ok_or(EpochError::EpochNotFound(epoch_id))?;

        if epoch.closed {
            return Err(EpochError::AlreadyClosed(epoch_id));
        }

        let borrow_count = epoch.borrows.len() as u64;
        let settlements: Vec<EpochSettlement> = epoch
            .borrows
            .iter()
            .map(|b| {
                let curve_price = b.epoch_price_ucr;
                let refund = b.ceiling_locked_ucr - curve_price;
                EpochSettlement {
                    borrow_id: b.borrow_id.clone(),
                    borrower_id: b.borrower_id.clone(),
                    publisher_id: publisher_id.clone(),
                    curve_price_ucr: curve_price,
                    refund_ucr: refund,
                }
            })
            .collect();

        epoch.closed = true;
        self.cumulative_borrows += borrow_count;
        self.last_epoch_borrow_count = borrow_count;

        Ok(settlements)
    }

    /// Current epoch rate (borrows/epoch) for the most recently closed epoch.
    /// Feed this into `compute_alpha` to compute the next epoch's curve exponent.
    pub fn prev_epoch_rate(&self) -> f64 {
        self.last_epoch_borrow_count as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_and_borrow(
        ledger: &mut BorrowEpochLedger,
        feature: &str,
        epoch_price: i64,
        ceiling: i64,
        borrower: &str,
    ) -> (u64, BorrowEntry) {
        let eid = ledger.open_epoch(feature, epoch_price, 0).unwrap();
        let entry = ledger.record_borrow(eid, borrower, feature, ceiling, 1).unwrap();
        (eid, entry)
    }

    // ── Core settlement invariant ─────────────────────────────────────────────

    #[test]
    fn settlement_curve_plus_refund_equals_ceiling() {
        let mut ledger = BorrowEpochLedger::new();
        let ceiling = 1_000_000_i64;
        let epoch_price = 450_000_i64;

        let (eid, _) = open_and_borrow(&mut ledger, "feat-a", epoch_price, ceiling, "borrower-1");
        let settlements = ledger.close_epoch(eid, "pub-1").unwrap();

        assert_eq!(settlements.len(), 1);
        let s = &settlements[0];
        assert_eq!(
            s.curve_price_ucr + s.refund_ucr,
            ceiling,
            "curve_price + refund must equal ceiling_locked"
        );
        assert_eq!(s.curve_price_ucr, epoch_price);
        assert_eq!(s.refund_ucr, ceiling - epoch_price);
    }

    #[test]
    fn settlement_invariant_holds_for_multiple_borrows() {
        let mut ledger = BorrowEpochLedger::new();
        let ceiling = 2_000_000_i64;
        let epoch_price = 900_000_i64;

        let eid = ledger.open_epoch("feat-b", epoch_price, 0).unwrap();
        for i in 0..5 {
            ledger
                .record_borrow(eid, format!("borrower-{i}"), "feat-b", ceiling, i)
                .unwrap();
        }
        let settlements = ledger.close_epoch(eid, "pub-1").unwrap();
        assert_eq!(settlements.len(), 5);
        for s in &settlements {
            assert_eq!(
                s.curve_price_ucr + s.refund_ucr,
                ceiling,
                "invariant must hold for every borrow"
            );
        }
    }

    // ── Escrow always covers the curve price ──────────────────────────────────

    #[test]
    fn curve_price_never_exceeds_ceiling_locked() {
        let mut ledger = BorrowEpochLedger::new();
        // Even if epoch_price == ceiling (worst case for borrower), no over-draw.
        let (eid, _) = open_and_borrow(&mut ledger, "feat-c", 500_000, 500_000, "b1");
        let settlements = ledger.close_epoch(eid, "pub-1").unwrap();
        let s = &settlements[0];
        assert!(s.curve_price_ucr <= s.curve_price_ucr + s.refund_ucr);
        assert_eq!(s.refund_ucr, 0); // zero refund when ceiling == curve_price
    }

    #[test]
    fn insufficient_escrow_rejected() {
        let mut ledger = BorrowEpochLedger::new();
        let eid = ledger.open_epoch("feat-d", 1_000_000, 0).unwrap();
        let err = ledger.record_borrow(eid, "b1", "feat-d", 999_999, 0).unwrap_err();
        assert!(matches!(err, EpochError::InsufficientEscrow { .. }));
    }

    // ── Epoch lifecycle guards ────────────────────────────────────────────────

    #[test]
    fn double_close_rejected() {
        let mut ledger = BorrowEpochLedger::new();
        let (eid, _) = open_and_borrow(&mut ledger, "feat-e", 100_000, 200_000, "b1");
        ledger.close_epoch(eid, "pub-1").unwrap();
        assert!(matches!(
            ledger.close_epoch(eid, "pub-1"),
            Err(EpochError::AlreadyClosed(_))
        ));
    }

    #[test]
    fn borrow_on_closed_epoch_rejected() {
        let mut ledger = BorrowEpochLedger::new();
        let (eid, _) = open_and_borrow(&mut ledger, "feat-f", 100_000, 200_000, "b1");
        ledger.close_epoch(eid, "pub-1").unwrap();
        assert!(matches!(
            ledger.record_borrow(eid, "b2", "feat-f", 200_000, 10),
            Err(EpochError::AlreadyClosed(_))
        ));
    }

    #[test]
    fn feature_mismatch_rejected() {
        let mut ledger = BorrowEpochLedger::new();
        let eid = ledger.open_epoch("feat-g", 100_000, 0).unwrap();
        assert!(matches!(
            ledger.record_borrow(eid, "b1", "feat-h", 200_000, 0),
            Err(EpochError::FeatureMismatch { .. })
        ));
    }

    // ── Cumulative borrow tracking ────────────────────────────────────────────

    #[test]
    fn cumulative_borrows_advance_after_close() {
        let mut ledger = BorrowEpochLedger::new();
        assert_eq!(ledger.cumulative_borrows, 0);

        let eid1 = ledger.open_epoch("feat-i", 100_000, 0).unwrap();
        for i in 0..3 {
            ledger.record_borrow(eid1, format!("b{i}"), "feat-i", 200_000, i).unwrap();
        }
        ledger.close_epoch(eid1, "pub-1").unwrap();
        assert_eq!(ledger.cumulative_borrows, 3);
        assert_eq!(ledger.prev_epoch_rate(), 3.0);

        // Second epoch: cumulative_borrows_at_open should be 3.
        let eid2 = ledger.open_epoch("feat-i", 90_000, 100).unwrap();
        ledger.record_borrow(eid2, "b3", "feat-i", 200_000, 101).unwrap();
        ledger.record_borrow(eid2, "b4", "feat-i", 200_000, 102).unwrap();
        ledger.close_epoch(eid2, "pub-1").unwrap();
        assert_eq!(ledger.cumulative_borrows, 5);
        assert_eq!(ledger.prev_epoch_rate(), 2.0);
    }

    // ── Bootstrap: first epoch with zero rate ─────────────────────────────────

    #[test]
    fn first_epoch_zero_rate_settles_at_epoch_price() {
        let mut ledger = BorrowEpochLedger::new();
        // Rate = 0 at bootstrap. Epoch price set by caller from curve (= base_price at n=0).
        let base_price = 1_000_000_i64;
        let ceiling = 2_000_000_i64;

        let (eid, _) = open_and_borrow(&mut ledger, "new-feat", base_price, ceiling, "pioneer");
        let settlements = ledger.close_epoch(eid, "publisher").unwrap();
        assert_eq!(settlements[0].curve_price_ucr, base_price);
        assert_eq!(settlements[0].refund_ucr, ceiling - base_price);
    }
}
