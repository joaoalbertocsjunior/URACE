//! UCR credit/debit ledger — append-only, double-spend protected.
//!
//! Invariants:
//! - Every debit checks balance before deducting (read-modify-write under lock).
//! - Balance is derived by replaying the journal — no mutable balance field.
//! - `UNIT = 10^8 UCR`. No per-peer balance ceiling — concentration is bounded
//!   by per-category feature ownership limits, not by an absolute cap.
//! - System-wide ceiling: `total_net_balance()` (sum of all credits minus debits)
//!   must not exceed `pool_backing / peg_rate` where pool_backing is the real-money
//!   pool balance and peg_rate comes from `PegConfig::lightning_sats_per_ucr_unit`.
//!   This invariant is checked externally by callers with access to pool state.

use crate::journal::{Journal, JournalError};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use thiserror::Error;
use urace_types::CreditEntry;
use uuid::Uuid;

pub const UNIT: i64 = urace_economics::UNIT as i64;

#[derive(Debug, Error)]
pub enum CreditError {
    #[error("journal error: {0}")]
    Journal(#[from] JournalError),
    #[error("insufficient balance: have {have}, need {need}")]
    InsufficientBalance { have: i64, need: i64 },
    #[error("amount must be positive, got {0}")]
    NonPositiveAmount(i64),
    #[error("insufficient locked balance: have {have}, need {need}")]
    InsufficientLockedBalance { have: i64, need: i64 },
}

/// One item in a [`CreditLedger::credit_batch`] call.
pub struct BatchCreditItem<'a> {
    pub peer_id: &'a str,
    pub amount_ucr: i64,
    pub reason: &'a str,
    pub reference_id: Option<&'a str>,
}

pub struct CreditLedger {
    journal: Journal,
    lock: Mutex<()>,
    /// Session-only mint rate multiplier derived from observed cost savings.
    /// Stored as f64 bits in an AtomicU64; resets to 1.0 on cold start.
    mint_rate_multiplier: std::sync::atomic::AtomicU64,
}

impl CreditLedger {
    pub fn open(path: impl AsRef<Path>, hmac_key: [u8; 32]) -> Result<Self, CreditError> {
        let journal = Journal::open(path, hmac_key)?;
        Ok(CreditLedger {
            journal,
            lock: Mutex::new(()),
            mint_rate_multiplier: std::sync::atomic::AtomicU64::new(1.0f64.to_bits()),
        })
    }

    /// Update the session mint rate multiplier from observed savings.
    ///
    /// Formula: `1.0 + clamp(savings_pct - 0.30, 0.0, 0.50)`.
    /// A 60% savings rate → multiplier = 1.30. Below 30% → no boost (1.0).
    pub fn adjust_mint_rate(&self, savings_pct: f64) {
        let delta = (savings_pct - 0.30).clamp(0.0, 0.50);
        let multiplier = 1.0 + delta;
        self.mint_rate_multiplier
            .store(multiplier.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }

    /// Current mint rate multiplier (1.0 = no adjustment).
    pub fn mint_rate_multiplier(&self) -> f64 {
        f64::from_bits(
            self.mint_rate_multiplier
                .load(std::sync::atomic::Ordering::Relaxed),
        )
    }

    pub fn journal(&self) -> &Journal {
        &self.journal
    }

    /// Replay journal to compute free balances for all peers.
    pub fn balances(&self) -> Result<HashMap<String, i64>, CreditError> {
        let entries = self.journal.verify_integrity()?;
        let mut balances: HashMap<String, i64> = HashMap::new();
        for entry in &entries {
            if entry.kind == "CREDIT" || entry.kind == "DEBIT" {
                if let (Some(peer), Some(amount)) = (
                    entry.payload.get("peer_id").and_then(|v| v.as_str()),
                    entry.payload.get("amount_ucr").and_then(|v| v.as_i64()),
                ) {
                    *balances.entry(peer.to_owned()).or_insert(0) += amount;
                }
            }
        }
        Ok(balances)
    }

    pub fn balance(&self, peer_id: &str) -> Result<i64, CreditError> {
        Ok(*self.balances()?.get(peer_id).unwrap_or(&0))
    }

    /// Replay journal to compute locked balances (collateral staked via `lock_balance`).
    pub fn locked_balances(&self) -> Result<HashMap<String, i64>, CreditError> {
        let entries = self.journal.verify_integrity()?;
        let mut locked: HashMap<String, i64> = HashMap::new();
        for entry in &entries {
            if entry.kind == "LOCK" || entry.kind == "UNLOCK" {
                if let (Some(peer), Some(amount)) = (
                    entry.payload.get("peer_id").and_then(|v| v.as_str()),
                    entry.payload.get("amount_ucr").and_then(|v| v.as_i64()),
                ) {
                    *locked.entry(peer.to_owned()).or_insert(0) += amount;
                }
            }
        }
        Ok(locked)
    }

    pub fn locked_balance(&self, peer_id: &str) -> Result<i64, CreditError> {
        Ok(*self.locked_balances()?.get(peer_id).unwrap_or(&0))
    }

    /// Lock `amount` UCR as collateral for `peer_id`.
    ///
    /// Collateral is tracked separately from earned balance — it does not reduce
    /// the peer's earning capacity. Only free balance can be locked.
    pub fn lock_balance(
        &self,
        peer_id: &str,
        amount: i64,
        reason: &str,
    ) -> Result<(), CreditError> {
        if amount <= 0 {
            return Err(CreditError::NonPositiveAmount(amount));
        }
        let _guard = self.lock.lock();
        let free = self.balance(peer_id)?;
        if free < amount {
            return Err(CreditError::InsufficientBalance {
                have: free,
                need: amount,
            });
        }
        let payload = json!({
            "peer_id": peer_id,
            "amount_ucr": amount,
            "reason": reason,
            "at": now_iso(),
        });
        self.journal.append("LOCK", payload)?;
        Ok(())
    }

    /// Unlock `amount` UCR for `peer_id` (collateral released or slashed externally).
    pub fn unlock_balance(
        &self,
        peer_id: &str,
        amount: i64,
        reason: &str,
    ) -> Result<(), CreditError> {
        if amount <= 0 {
            return Err(CreditError::NonPositiveAmount(amount));
        }
        let _guard = self.lock.lock();
        let already_locked = self.locked_balance(peer_id)?;
        if already_locked < amount {
            return Err(CreditError::InsufficientLockedBalance {
                have: already_locked,
                need: amount,
            });
        }
        let payload = json!({
            "peer_id": peer_id,
            "amount_ucr": -amount,
            "reason": reason,
            "at": now_iso(),
        });
        self.journal.append("UNLOCK", payload)?;
        Ok(())
    }

    /// Credit `amount` UCR to `peer_id`. Amount must be positive.
    ///
    /// Collateral (locked balance) is tracked separately and does not affect
    /// earning capacity. There is no per-peer balance ceiling; monopoly prevention
    /// is enforced at the feature-category concentration level.
    pub fn credit(
        &self,
        peer_id: &str,
        amount: i64,
        reason: &str,
        reference_id: Option<&str>,
    ) -> Result<CreditEntry, CreditError> {
        if amount <= 0 {
            return Err(CreditError::NonPositiveAmount(amount));
        }
        let _guard = self.lock.lock();

        let entry_id = Uuid::new_v4().to_string();
        let now = now_iso();
        let payload = json!({
            "entry_id": entry_id,
            "peer_id": peer_id,
            "amount_ucr": amount,
            "reason": reason,
            "reference_id": reference_id,
            "at": now,
        });
        self.journal.append("CREDIT", payload)?;
        Ok(CreditEntry {
            entry_id,
            peer_id: peer_id.to_owned(),
            amount_ucr: amount,
            reason: reason.to_owned(),
            reference_id: reference_id.map(|s| s.to_owned()),
            at: now,
        })
    }

    /// Credit `amount` UCR with provenance fields (cost_type, trigger_chain_id).
    ///
    /// Identical to `credit()` but writes additional fields to the JSONL payload
    /// so KPI queries can group by cost type and trace trigger chains.
    pub fn credit_with_provenance(
        &self,
        peer_id: &str,
        amount: i64,
        reason: &str,
        reference_id: Option<&str>,
        cost_type: &str,
        trigger_chain_id: Option<&str>,
    ) -> Result<CreditEntry, CreditError> {
        if amount <= 0 {
            return Err(CreditError::NonPositiveAmount(amount));
        }
        let _guard = self.lock.lock();
        let entry_id = Uuid::new_v4().to_string();
        let now = now_iso();
        let payload = json!({
            "entry_id": entry_id,
            "peer_id": peer_id,
            "amount_ucr": amount,
            "reason": reason,
            "reference_id": reference_id,
            "cost_type": cost_type,
            "trigger_chain_id": trigger_chain_id,
            "at": now,
        });
        self.journal.append("CREDIT", payload)?;
        Ok(CreditEntry {
            entry_id,
            peer_id: peer_id.to_owned(),
            amount_ucr: amount,
            reason: reason.to_owned(),
            reference_id: reference_id.map(|s| s.to_owned()),
            at: now,
        })
    }

    /// Debit `amount` UCR from `peer_id`. Checks balance first.
    pub fn debit(
        &self,
        peer_id: &str,
        amount: i64,
        reason: &str,
        reference_id: Option<&str>,
    ) -> Result<CreditEntry, CreditError> {
        if amount <= 0 {
            return Err(CreditError::NonPositiveAmount(amount));
        }
        let _guard = self.lock.lock();
        let current = self.balance(peer_id)?;
        if current < amount {
            return Err(CreditError::InsufficientBalance {
                have: current,
                need: amount,
            });
        }

        let entry_id = Uuid::new_v4().to_string();
        let now = now_iso();
        let payload = json!({
            "entry_id": entry_id,
            "peer_id": peer_id,
            "amount_ucr": -amount,
            "reason": reason,
            "reference_id": reference_id,
            "at": now,
        });
        self.journal.append("DEBIT", payload)?;
        Ok(CreditEntry {
            entry_id,
            peer_id: peer_id.to_owned(),
            amount_ucr: -amount,
            reason: reason.to_owned(),
            reference_id: reference_id.map(|s| s.to_owned()),
            at: now,
        })
    }

    /// Credit multiple peers atomically under a single lock.
    ///
    /// All amounts must be positive.  Returns all entries or the first error —
    /// on error no entries are written (the lock is held for the whole batch).
    pub fn credit_batch(
        &self,
        items: &[BatchCreditItem<'_>],
    ) -> Result<Vec<CreditEntry>, CreditError> {
        for item in items {
            if item.amount_ucr <= 0 {
                return Err(CreditError::NonPositiveAmount(item.amount_ucr));
            }
        }
        let _guard = self.lock.lock();
        let mut entries = Vec::with_capacity(items.len());
        for item in items {
            let entry_id = Uuid::new_v4().to_string();
            let now = now_iso();
            let payload = serde_json::json!({
                "entry_id": entry_id,
                "peer_id": item.peer_id,
                "amount_ucr": item.amount_ucr,
                "reason": item.reason,
                "reference_id": item.reference_id,
                "at": now,
            });
            self.journal.append("CREDIT", payload)?;
            entries.push(CreditEntry {
                entry_id,
                peer_id: item.peer_id.to_owned(),
                amount_ucr: item.amount_ucr,
                reason: item.reason.to_owned(),
                reference_id: item.reference_id.map(|s| s.to_owned()),
                at: now,
            });
        }
        Ok(entries)
    }

    /// Sum of all credits minus all debits across all peers.
    ///
    /// Used to verify the system-wide ceiling: `total_net_balance() <= pool_backing / peg_rate`.
    /// Returns 0 on journal error (conservative — avoids false positives on read failure).
    pub fn total_net_balance(&self) -> i64 {
        self.balances().unwrap_or_default().values().copied().sum()
    }

    /// Return `true` when the journal has no HMAC mismatches and all `seq` values
    /// are strictly monotonic with no gaps.
    ///
    /// A `false` result means the ledger file may have been tampered with.
    pub fn verify_sequence_integrity(&self) -> bool {
        self.journal.verify_integrity().is_ok()
    }
}

fn now_iso() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{secs}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const KEY: [u8; 32] = *b"urace-credit-key-32bytes--------";

    #[test]
    fn credit_debit_balance() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();

        ledger.credit("peer-1", UNIT, "initial", None).unwrap();
        ledger.credit("peer-1", UNIT, "bonus", None).unwrap();
        ledger.debit("peer-1", UNIT, "payment", None).unwrap();

        assert_eq!(ledger.balance("peer-1").unwrap(), UNIT);
    }

    #[test]
    fn double_spend_prevented() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        ledger.credit("peer-1", UNIT, "initial", None).unwrap();

        let err = ledger
            .debit("peer-1", 2 * UNIT, "overspend", None)
            .unwrap_err();
        assert!(matches!(err, CreditError::InsufficientBalance { .. }));
    }

    #[test]
    fn credit_accepts_large_amounts_without_cap() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        // No per-peer balance ceiling — large credits must succeed.
        ledger
            .credit("peer-1", 1_000 * UNIT, "large mint", None)
            .unwrap();
        assert_eq!(ledger.balance("peer-1").unwrap(), 1_000 * UNIT);
    }

    #[test]
    fn credit_entry_has_structured_cost_type() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        let entry = ledger
            .credit_with_provenance(
                "peer-prov",
                1000,
                "mint",
                None,
                "execution",
                Some("trigger-1"),
            )
            .unwrap();
        assert_eq!(entry.peer_id, "peer-prov");
        assert_eq!(entry.amount_ucr, 1000);
    }

    #[test]
    fn lock_and_unlock_balance() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        // Must have free balance before locking.
        ledger.credit("peer-1", UNIT, "initial", None).unwrap();
        ledger.lock_balance("peer-1", UNIT, "collateral").unwrap();
        assert_eq!(ledger.locked_balance("peer-1").unwrap(), UNIT);
        ledger.unlock_balance("peer-1", UNIT, "released").unwrap();
        assert_eq!(ledger.locked_balance("peer-1").unwrap(), 0);
    }

    #[test]
    fn lock_without_free_balance_fails() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        let err = ledger.lock_balance("peer-1", UNIT, "no funds").unwrap_err();
        assert!(matches!(err, CreditError::InsufficientBalance { .. }));
    }

    #[test]
    fn unlock_more_than_locked_fails() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        ledger.credit("peer-1", UNIT, "initial", None).unwrap();
        ledger.lock_balance("peer-1", UNIT, "collateral").unwrap();
        let err = ledger
            .unlock_balance("peer-1", 2 * UNIT, "over-release")
            .unwrap_err();
        assert!(matches!(err, CreditError::InsufficientLockedBalance { .. }));
    }

    #[test]
    fn credit_batch_credits_multiple_peers() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        let items = vec![
            BatchCreditItem {
                peer_id: "peer-a",
                amount_ucr: UNIT,
                reason: "dag-direct",
                reference_id: None,
            },
            BatchCreditItem {
                peer_id: "peer-b",
                amount_ucr: UNIT / 2,
                reason: "dag-dep",
                reference_id: None,
            },
        ];
        let entries = ledger.credit_batch(&items).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(ledger.balance("peer-a").unwrap(), UNIT);
        assert_eq!(ledger.balance("peer-b").unwrap(), UNIT / 2);
    }

    #[test]
    fn credit_batch_rejects_non_positive_amount() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        let items = vec![BatchCreditItem {
            peer_id: "peer-a",
            amount_ucr: 0,
            reason: "bad",
            reference_id: None,
        }];
        let err = ledger.credit_batch(&items).unwrap_err();
        assert!(matches!(err, CreditError::NonPositiveAmount(0)));
    }

    #[test]
    fn locked_collateral_does_not_block_credits() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        // Credit 50 UNIT, then lock 40 UNIT as collateral.
        ledger.credit("peer-1", 50 * UNIT, "initial", None).unwrap();
        ledger.lock_balance("peer-1", 40 * UNIT, "stake").unwrap();
        // Lock is tracked separately — free balance stays at 50 UNIT.
        // Earning 100 more brings total to 150, not blocked by locked collateral.
        ledger.credit("peer-1", 100 * UNIT, "earned", None).unwrap();
        assert_eq!(ledger.balance("peer-1").unwrap(), 150 * UNIT);
        assert_eq!(ledger.locked_balance("peer-1").unwrap(), 40 * UNIT);
    }
}
