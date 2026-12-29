//! Double-entry economic ledger for URACE.
//!
//! Every economic event debits one account and credits another,
//! maintaining the invariant that all balances sum to zero.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// A double-entry economic event: every event debits one account and credits another.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EconomicEvent {
    pub event_id: String,
    pub debit_account: String,
    pub credit_account: String,
    /// Must be > 0.
    pub amount_units: u64,
    pub description: String,
    pub epoch: u64,
    pub timestamp_ms: u64,
    pub authority_ref: String,
    pub idempotency_key: String,
}

impl EconomicEvent {
    pub fn new(
        debit: &str,
        credit: &str,
        amount: u64,
        description: &str,
        idempotency_key: &str,
    ) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Self {
            event_id: Uuid::now_v7().to_string(),
            debit_account: debit.to_owned(),
            credit_account: credit.to_owned(),
            amount_units: amount,
            description: description.to_owned(),
            epoch: 0,
            timestamp_ms: now,
            authority_ref: String::new(),
            idempotency_key: idempotency_key.to_owned(),
        }
    }
}

#[derive(Debug, Default)]
pub struct DoubleEntryLedger {
    events: Vec<EconomicEvent>,
    /// account_id → balance (negative for net-debit accounts)
    balances: HashMap<String, i64>,
    /// idempotency_key → event_id
    idempotency_index: HashMap<String, String>,
}

impl DoubleEntryLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an event. Returns `Err` if amount == 0, debit == credit,
    /// or idempotency key already seen.
    pub fn record(&mut self, event: EconomicEvent) -> Result<(), LedgerError> {
        if event.amount_units == 0 {
            return Err(LedgerError::ZeroAmount);
        }
        if event.debit_account == event.credit_account {
            return Err(LedgerError::SameAccount);
        }
        if !event.idempotency_key.is_empty() {
            if let Some(existing) = self.idempotency_index.get(&event.idempotency_key) {
                return Err(LedgerError::DuplicateIdempotencyKey(existing.clone()));
            }
            self.idempotency_index
                .insert(event.idempotency_key.clone(), event.event_id.clone());
        }
        *self
            .balances
            .entry(event.debit_account.clone())
            .or_insert(0) -= event.amount_units as i64;
        *self
            .balances
            .entry(event.credit_account.clone())
            .or_insert(0) += event.amount_units as i64;
        self.events.push(event);
        Ok(())
    }

    pub fn balance(&self, account_id: &str) -> i64 {
        *self.balances.get(account_id).unwrap_or(&0)
    }

    /// Invariant: sum of all balances must equal zero (double-entry).
    pub fn verify_balance_invariant(&self) -> bool {
        self.balances.values().sum::<i64>() == 0
    }

    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    pub fn get_events(&self) -> &[EconomicEvent] {
        &self.events
    }
}

#[derive(Debug, PartialEq)]
pub enum LedgerError {
    ZeroAmount,
    SameAccount,
    DuplicateIdempotencyKey(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_event(debit: &str, credit: &str, amount: u64, key: &str) -> EconomicEvent {
        EconomicEvent::new(debit, credit, amount, "test", key)
    }

    #[test]
    fn test_double_entry_balance_invariant() {
        let mut ledger = DoubleEntryLedger::new();
        ledger.record(make_event("A", "B", 100, "k1")).unwrap();
        assert!(ledger.verify_balance_invariant());
    }

    #[test]
    fn test_zero_amount_rejected() {
        let mut ledger = DoubleEntryLedger::new();
        let result = ledger.record(make_event("A", "B", 0, "k2"));
        assert_eq!(result, Err(LedgerError::ZeroAmount));
    }

    #[test]
    fn test_same_account_rejected() {
        let mut ledger = DoubleEntryLedger::new();
        let result = ledger.record(make_event("A", "A", 100, "k3"));
        assert_eq!(result, Err(LedgerError::SameAccount));
    }

    #[test]
    fn test_idempotency_key_prevents_duplicate() {
        let mut ledger = DoubleEntryLedger::new();
        ledger.record(make_event("A", "B", 100, "dup-key")).unwrap();
        let result = ledger.record(make_event("A", "B", 50, "dup-key"));
        assert!(matches!(
            result,
            Err(LedgerError::DuplicateIdempotencyKey(_))
        ));
    }

    #[test]
    fn test_balance_tracks_correctly() {
        let mut ledger = DoubleEntryLedger::new();
        ledger.record(make_event("A", "B", 100, "k4")).unwrap();
        assert_eq!(ledger.balance("A"), -100);
        assert_eq!(ledger.balance("B"), 100);
    }

    #[test]
    fn test_multiple_events_maintain_invariant() {
        let mut ledger = DoubleEntryLedger::new();
        ledger.record(make_event("A", "B", 100, "k5")).unwrap();
        ledger.record(make_event("B", "C", 50, "k6")).unwrap();
        ledger.record(make_event("C", "A", 30, "k7")).unwrap();
        assert!(ledger.verify_balance_invariant());
        assert_eq!(ledger.event_count(), 3);
    }
}
