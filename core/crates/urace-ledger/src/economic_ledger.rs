//! Double-entry economic ledger for URACE — ECO-SPEC-2.
//!
//! Account types map to the four roles in the economic model:
//! Contributor, Verifier, FundingPool, SettlementEscrow.
//! Every `record_event` atomically debits one account and credits another,
//! maintaining the invariant that sum(all balances) == 0.

use std::collections::HashMap;
use uuid::Uuid;

// ── Account model ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AccountType {
    Contributor,
    Verifier,
    FundingPool,
    SettlementEscrow,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EconomicAccount {
    pub account_id: String,
    pub account_type: AccountType,
    /// Signed balance: positive = net-credit, negative = net-debit.
    pub balance_units: i64,
    pub created_at_ms: u64,
}

impl EconomicAccount {
    fn new(account_id: impl Into<String>, account_type: AccountType) -> Self {
        let now = now_ms();
        Self {
            account_id: account_id.into(),
            account_type,
            balance_units: 0,
            created_at_ms: now,
        }
    }
}

// ── Event model ───────────────────────────────────────────────────────────────

/// A double-entry event: every event debits one account and credits another.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EconomicEvent {
    pub event_id: String,
    /// Account that is debited (balance decremented).
    pub debit_account: String,
    /// Account that is credited (balance incremented).
    pub credit_account: String,
    /// Must be > 0.
    pub amount_units: u64,
    pub description: String,
    /// Optional reference to the work item that triggered this event.
    pub work_ref: Option<String>,
    pub timestamp_ms: u64,
}

impl EconomicEvent {
    pub fn new(
        debit_account: impl Into<String>,
        credit_account: impl Into<String>,
        amount_units: u64,
        description: impl Into<String>,
        work_ref: Option<String>,
    ) -> Self {
        Self {
            event_id: Uuid::now_v7().to_string(),
            debit_account: debit_account.into(),
            credit_account: credit_account.into(),
            amount_units,
            description: description.into(),
            work_ref,
            timestamp_ms: now_ms(),
        }
    }
}

// ── Ledger ────────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq)]
pub enum LedgerError {
    SameAccount,
    ZeroAmount,
    AccountNotFound(String),
    InsufficientBalance {
        account: String,
        balance: i64,
        requested: u64,
    },
}

/// In-memory double-entry ledger for economic events.
///
/// Accounts are auto-created on first use. Each `record_event` call
/// atomically adjusts both sides; the invariant `sum(balances) == 0` always holds.
#[derive(Debug, Default)]
pub struct DoubleEntryLedger {
    accounts: HashMap<String, EconomicAccount>,
    events: Vec<EconomicEvent>,
}

impl DoubleEntryLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register an account explicitly. Idempotent — a second call with the same id
    /// leaves the existing account unchanged.
    pub fn register_account(&mut self, account_id: &str, account_type: AccountType) {
        self.accounts
            .entry(account_id.to_owned())
            .or_insert_with(|| EconomicAccount::new(account_id, account_type));
    }

    /// Record a double-entry event.
    ///
    /// Errors:
    /// - `ZeroAmount` — amount must be > 0.
    /// - `SameAccount` — debit and credit must differ.
    /// - `AccountNotFound` — either account has not been registered.
    pub fn record_event(&mut self, event: EconomicEvent) -> Result<(), LedgerError> {
        if event.amount_units == 0 {
            return Err(LedgerError::ZeroAmount);
        }
        if event.debit_account == event.credit_account {
            return Err(LedgerError::SameAccount);
        }
        if !self.accounts.contains_key(&event.debit_account) {
            return Err(LedgerError::AccountNotFound(event.debit_account.clone()));
        }
        if !self.accounts.contains_key(&event.credit_account) {
            return Err(LedgerError::AccountNotFound(event.credit_account.clone()));
        }
        let amount = event.amount_units as i64;
        self.accounts
            .get_mut(&event.debit_account)
            .expect("validated above")
            .balance_units -= amount;
        self.accounts
            .get_mut(&event.credit_account)
            .expect("validated above")
            .balance_units += amount;
        self.events.push(event);
        Ok(())
    }

    /// Return the signed balance for `account_id`, or 0 if not found.
    pub fn balance_of(&self, account_id: &str) -> i64 {
        self.accounts
            .get(account_id)
            .map(|a| a.balance_units)
            .unwrap_or(0)
    }

    /// Invariant: sum of all balances equals zero (double-entry property).
    pub fn balance_invariant_holds(&self) -> bool {
        self.accounts.values().map(|a| a.balance_units).sum::<i64>() == 0
    }

    pub fn event_count(&self) -> usize {
        self.events.len()
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> DoubleEntryLedger {
        let mut ledger = DoubleEntryLedger::new();
        ledger.register_account("pool", AccountType::FundingPool);
        ledger.register_account("contributor-alice", AccountType::Contributor);
        ledger.register_account("verifier-bob", AccountType::Verifier);
        ledger.register_account("escrow", AccountType::SettlementEscrow);
        ledger
    }

    #[test]
    fn record_event_updates_balances() {
        let mut ledger = setup();
        let event = EconomicEvent::new("pool", "contributor-alice", 500, "reward", None);
        ledger.record_event(event).unwrap();
        assert_eq!(ledger.balance_of("pool"), -500);
        assert_eq!(ledger.balance_of("contributor-alice"), 500);
    }

    #[test]
    fn balance_invariant_holds_after_events() {
        let mut ledger = setup();
        let e1 = EconomicEvent::new("pool", "contributor-alice", 300, "r1", None);
        let e2 = EconomicEvent::new("contributor-alice", "escrow", 100, "r2", None);
        ledger.record_event(e1).unwrap();
        ledger.record_event(e2).unwrap();
        assert!(ledger.balance_invariant_holds());
    }

    #[test]
    fn zero_amount_rejected() {
        let mut ledger = setup();
        let event = EconomicEvent::new("pool", "contributor-alice", 0, "zero", None);
        assert_eq!(ledger.record_event(event), Err(LedgerError::ZeroAmount));
    }

    #[test]
    fn same_account_rejected() {
        let mut ledger = setup();
        let event = EconomicEvent::new("pool", "pool", 100, "self", None);
        assert_eq!(ledger.record_event(event), Err(LedgerError::SameAccount));
    }

    #[test]
    fn missing_account_rejected() {
        let mut ledger = setup();
        let event = EconomicEvent::new("pool", "ghost", 100, "missing", None);
        assert!(matches!(
            ledger.record_event(event),
            Err(LedgerError::AccountNotFound(_))
        ));
    }

    #[test]
    fn invariant_holds_on_empty_ledger() {
        let ledger = DoubleEntryLedger::new();
        assert!(ledger.balance_invariant_holds());
    }

    #[test]
    fn multiple_events_maintain_invariant() {
        let mut ledger = setup();
        ledger
            .record_event(EconomicEvent::new(
                "pool",
                "contributor-alice",
                100,
                "a",
                None,
            ))
            .unwrap();
        ledger
            .record_event(EconomicEvent::new(
                "contributor-alice",
                "verifier-bob",
                50,
                "b",
                None,
            ))
            .unwrap();
        ledger
            .record_event(EconomicEvent::new("verifier-bob", "escrow", 25, "c", None))
            .unwrap();
        assert!(ledger.balance_invariant_holds());
        assert_eq!(ledger.event_count(), 3);
    }

    #[test]
    fn all_account_types_registerable() {
        let mut ledger = DoubleEntryLedger::new();
        ledger.register_account("a", AccountType::Contributor);
        ledger.register_account("b", AccountType::Verifier);
        ledger.register_account("c", AccountType::FundingPool);
        ledger.register_account("d", AccountType::SettlementEscrow);
        assert!(ledger.balance_invariant_holds());
    }
}
