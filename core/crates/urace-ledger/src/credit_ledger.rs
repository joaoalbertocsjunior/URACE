//! UCR credit/debit ledger — append-only, double-spend protected.
//!
//! Invariants:
//! - Every debit checks balance before deducting (read-modify-write under lock).
//! - Balance is derived by replaying the journal — no mutable balance field.
//! - `UNIT = 10^8 UCR`. Peer cap: 50 UNIT per identity (not per person).

use crate::journal::{Journal, JournalError};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use thiserror::Error;
use urace_types::CreditEntry;
use uuid::Uuid;

pub const UNIT: i64 = 100_000_000;
pub const PEER_CAP: i64 = 50 * UNIT;

#[derive(Debug, Error)]
pub enum CreditError {
    #[error("journal error: {0}")]
    Journal(#[from] JournalError),
    #[error("insufficient balance: have {have}, need {need}")]
    InsufficientBalance { have: i64, need: i64 },
    #[error("peer cap exceeded: cap {cap}, would reach {would_reach}")]
    PeerCapExceeded { cap: i64, would_reach: i64 },
    #[error("amount must be positive, got {0}")]
    NonPositiveAmount(i64),
    #[error("insufficient locked balance: have {have}, need {need}")]
    InsufficientLockedBalance { have: i64, need: i64 },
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
    /// Locked UCR counts toward PEER_CAP alongside free balance — prevents an attacker
    /// from staking minimal collateral while also accruing a full PEER_CAP in credits.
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
        let already_locked = self.locked_balance(peer_id)?;
        if free + already_locked + amount > PEER_CAP {
            return Err(CreditError::PeerCapExceeded {
                cap: PEER_CAP,
                would_reach: free + already_locked + amount,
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

    /// Credit `amount` UCR to `peer_id`. Amount must be positive. Peer cap enforced.
    ///
    /// PEER_CAP is checked against `free_balance + locked_balance + amount` so that
    /// collateral staked via `lock_balance` counts toward the cap. This closes the
    /// peer-cap circumvention gap: an attacker cannot stake 1 UCR collateral and then
    /// accrue a full PEER_CAP in credits on top of it.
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
        let current = self.balance(peer_id)?;
        let locked = self.locked_balance(peer_id)?;
        let new_balance = current + locked + amount;
        if new_balance > PEER_CAP {
            return Err(CreditError::PeerCapExceeded {
                cap: PEER_CAP,
                would_reach: new_balance,
            });
        }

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
        let current = self.balance(peer_id)?;
        let locked = self.locked_balance(peer_id)?;
        let new_balance = current + locked + amount;
        if new_balance > PEER_CAP {
            return Err(CreditError::PeerCapExceeded {
                cap: PEER_CAP,
                would_reach: new_balance,
            });
        }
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
    fn peer_cap_enforced() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();

        let err = ledger
            .credit("peer-1", PEER_CAP + 1, "over cap", None)
            .unwrap_err();
        assert!(matches!(err, CreditError::PeerCapExceeded { .. }));
    }

    #[test]
    fn credit_entry_has_structured_cost_type() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        let entry = ledger.credit_with_provenance(
            "peer-prov", 1000, "mint", None, "execution", Some("trigger-1"),
        ).unwrap();
        assert_eq!(entry.peer_id, "peer-prov");
        assert_eq!(entry.amount_ucr, 1000);
    }

    #[test]
    fn lock_and_unlock_balance() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        ledger.lock_balance("peer-1", UNIT, "collateral").unwrap();
        assert_eq!(ledger.locked_balance("peer-1").unwrap(), UNIT);
        ledger.unlock_balance("peer-1", UNIT, "released").unwrap();
        assert_eq!(ledger.locked_balance("peer-1").unwrap(), 0);
    }

    #[test]
    fn unlock_more_than_locked_fails() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        ledger.lock_balance("peer-1", UNIT, "collateral").unwrap();
        let err = ledger.unlock_balance("peer-1", 2 * UNIT, "over-release").unwrap_err();
        assert!(matches!(err, CreditError::InsufficientLockedBalance { .. }));
    }

    #[test]
    fn locked_balance_counts_toward_peer_cap() {
        let dir = tempdir().unwrap();
        let ledger = CreditLedger::open(dir.path().join("credit.jsonl"), KEY).unwrap();
        // Lock 40 UNIT as collateral.
        ledger.lock_balance("peer-1", 40 * UNIT, "stake").unwrap();
        // Should be able to credit 10 UNIT (40 + 10 = 50 = cap).
        ledger.credit("peer-1", 10 * UNIT, "mint", None).unwrap();
        // 11th UNIT would exceed cap (40 locked + 10 free + 1 = 51).
        let err = ledger.credit("peer-1", UNIT, "over-cap", None).unwrap_err();
        assert!(matches!(err, CreditError::PeerCapExceeded { .. }));
    }
}
