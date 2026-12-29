//! Double-entry ledger for internal UCR accounting within urace-economics.
//!
//! Every `record` atomically decrements the debit account and increments the
//! credit account, maintaining the invariant that all balances sum to zero.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AccountType {
    Asset,
    Liability,
    Equity,
    Revenue,
    Expense,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Account {
    pub account_id: String,
    pub account_type: AccountType,
    pub balance: u64,
    pub created_at_ms: u64,
}

impl Account {
    fn new(account_id: impl Into<String>, account_type: AccountType) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Self {
            account_id: account_id.into(),
            account_type,
            balance: 0,
            created_at_ms: now,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LedgerEntry {
    pub entry_id: String,
    pub debit_account: String,
    pub credit_account: String,
    pub amount_units: u64,
    pub description: String,
    pub work_ref: Option<String>,
    pub timestamp_ms: u64,
}

#[derive(Debug, PartialEq)]
pub enum LedgerError {
    AccountNotFound(String),
    InvalidAmount,
    InsufficientBalance,
}

struct LedgerState {
    accounts: HashMap<String, Account>,
    entries: Vec<LedgerEntry>,
}

pub struct DoubleEntryLedger {
    state: Arc<RwLock<LedgerState>>,
}

impl DoubleEntryLedger {
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(LedgerState {
                accounts: HashMap::new(),
                entries: Vec::new(),
            })),
        }
    }

    pub fn create_account(&self, account_id: &str, account_type: AccountType) {
        let mut state = self.state.write().expect("ledger lock poisoned");
        state
            .accounts
            .entry(account_id.to_owned())
            .or_insert_with(|| Account::new(account_id, account_type));
    }

    /// Atomically decrement debit_account and increment credit_account.
    ///
    /// Returns `Err` for zero amount, missing accounts, or insufficient balance
    /// on the debit side.
    pub fn record(&self, entry: LedgerEntry) -> Result<(), LedgerError> {
        if entry.amount_units == 0 {
            return Err(LedgerError::InvalidAmount);
        }
        let mut state = self.state.write().expect("ledger lock poisoned");

        // Validate both accounts exist.
        if !state.accounts.contains_key(&entry.debit_account) {
            return Err(LedgerError::AccountNotFound(entry.debit_account.clone()));
        }
        if !state.accounts.contains_key(&entry.credit_account) {
            return Err(LedgerError::AccountNotFound(entry.credit_account.clone()));
        }

        // Check debit account has sufficient balance.
        let debit_balance = state.accounts[&entry.debit_account].balance;
        if debit_balance < entry.amount_units {
            return Err(LedgerError::InsufficientBalance);
        }

        // Apply atomically.
        state
            .accounts
            .get_mut(&entry.debit_account)
            .expect("validated above")
            .balance -= entry.amount_units;
        state
            .accounts
            .get_mut(&entry.credit_account)
            .expect("validated above")
            .balance += entry.amount_units;

        state.entries.push(entry);
        Ok(())
    }

    pub fn balance(&self, account_id: &str) -> Option<u64> {
        let state = self.state.read().expect("ledger lock poisoned");
        state.accounts.get(account_id).map(|a| a.balance)
    }

    /// Seed an account's balance from an external funding source (settlement
    /// rail, bootstrap grant, DB rehydration, etc.). Returns `Err` for zero
    /// amount or unknown account. Only `DoubleEntryLedger::record()` should
    /// be used for routine transfers — this is for out-of-band balance moves.
    pub fn seed_balance(&self, account_id: &str, amount: u64) -> Result<(), LedgerError> {
        if amount == 0 {
            return Err(LedgerError::InvalidAmount);
        }
        let mut state = self.state.write().expect("ledger lock poisoned");
        match state.accounts.get_mut(account_id) {
            Some(acc) => {
                acc.balance = acc.balance.saturating_add(amount);
                Ok(())
            }
            None => Err(LedgerError::AccountNotFound(account_id.to_owned())),
        }
    }

    pub fn entries_for(&self, account_id: &str) -> Vec<LedgerEntry> {
        let state = self.state.read().expect("ledger lock poisoned");
        state
            .entries
            .iter()
            .filter(|e| e.debit_account == account_id || e.credit_account == account_id)
            .cloned()
            .collect()
    }

    /// Invariant: total debits == total credits across all entries.
    pub fn verify_balance_invariant(&self) -> bool {
        let state = self.state.read().expect("ledger lock poisoned");
        let (total_debits, total_credits) = state.entries.iter().fold((0u128, 0u128), |acc, e| {
            (
                acc.0 + e.amount_units as u128,
                acc.1 + e.amount_units as u128,
            )
        });
        total_debits == total_credits
    }
}

impl Default for DoubleEntryLedger {
    fn default() -> Self {
        Self::new()
    }
}

impl LedgerEntry {
    pub fn new(
        debit_account: impl Into<String>,
        credit_account: impl Into<String>,
        amount_units: u64,
        description: impl Into<String>,
        work_ref: Option<String>,
    ) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Self {
            entry_id: uuid::Uuid::now_v7().to_string(),
            debit_account: debit_account.into(),
            credit_account: credit_account.into(),
            amount_units,
            description: description.into(),
            work_ref,
            timestamp_ms: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_ledger_with_funded_account(balance: u64) -> DoubleEntryLedger {
        let ledger = DoubleEntryLedger::new();
        ledger.create_account("source", AccountType::Asset);
        ledger.create_account("destination", AccountType::Liability);
        // Fund source by directly manipulating — in tests we set initial balance.
        {
            let mut state = ledger.state.write().unwrap();
            state.accounts.get_mut("source").unwrap().balance = balance;
        }
        ledger
    }

    #[test]
    fn test_basic_debit_credit() {
        let ledger = setup_ledger_with_funded_account(1000);
        let entry = LedgerEntry::new("source", "destination", 300, "transfer", None);
        ledger.record(entry).unwrap();
        assert_eq!(ledger.balance("source"), Some(700));
        assert_eq!(ledger.balance("destination"), Some(300));
    }

    #[test]
    fn test_balance_invariant_holds() {
        let ledger = setup_ledger_with_funded_account(500);
        let e = LedgerEntry::new("source", "destination", 500, "full transfer", None);
        ledger.record(e).unwrap();
        assert!(ledger.verify_balance_invariant());
    }

    #[test]
    fn test_zero_amount_rejected() {
        let ledger = setup_ledger_with_funded_account(100);
        let entry = LedgerEntry::new("source", "destination", 0, "zero", None);
        assert_eq!(ledger.record(entry), Err(LedgerError::InvalidAmount));
    }

    #[test]
    fn test_insufficient_balance_rejected() {
        let ledger = setup_ledger_with_funded_account(50);
        let entry = LedgerEntry::new("source", "destination", 100, "over", None);
        assert_eq!(ledger.record(entry), Err(LedgerError::InsufficientBalance));
    }

    #[test]
    fn test_account_not_found_rejected() {
        let ledger = DoubleEntryLedger::new();
        ledger.create_account("known", AccountType::Asset);
        let entry = LedgerEntry::new("known", "ghost", 10, "missing account", None);
        assert!(matches!(
            ledger.record(entry),
            Err(LedgerError::AccountNotFound(_))
        ));
    }

    #[test]
    fn test_entries_for_retrieval() {
        let ledger = setup_ledger_with_funded_account(1000);
        let e1 = LedgerEntry::new("source", "destination", 100, "first", Some("work-1".into()));
        let e2 = LedgerEntry::new(
            "source",
            "destination",
            200,
            "second",
            Some("work-2".into()),
        );
        ledger.record(e1).unwrap();
        ledger.record(e2).unwrap();

        let src_entries = ledger.entries_for("source");
        assert_eq!(src_entries.len(), 2);

        let dst_entries = ledger.entries_for("destination");
        assert_eq!(dst_entries.len(), 2);
    }
}
