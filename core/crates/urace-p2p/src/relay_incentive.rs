//! 25-B — Relay incentive: peer credit for successful task relay.
//!
//! When Peer A relays a work request to Peer B and Peer B completes it
//! successfully (APS-accepted), Peer A earns a small relay credit.
//!
//! Credit is issued via the Economic Ledger after APS acceptance — never before.
//! This mirrors the ECO-01 invariant: `score_delta > 0` required before mint.

use serde::{Deserialize, Serialize};

/// Fraction of the task reward paid to the relay peer (5 %).
/// Stored as an integer: `relay_credit = task_reward * RELAY_FEE_FRACTION / 100`.
#[deprecated(since = "0.11.0", note = "use relay_reward() with borrow_price × volume")]
pub const RELAY_FEE_FRACTION: u64 = 5;

/// Volume-based relay reward for peers that relay borrow requests.
///
/// `borrow_price_ucr` × `borrows_relayed` × `rate`.
pub fn relay_reward(borrow_price_ucr: u64, borrows_relayed: u64, rate: f64) -> u64 {
    (borrow_price_ucr as f64 * borrows_relayed as f64 * rate).round() as u64
}

/// Record of a relayed task and its credit state.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RelayRecord {
    /// Unique task identifier.
    pub task_id: String,
    /// Peer that relayed the task to us.
    pub relay_peer: String,
    /// Total task reward (in UCR base units).
    pub task_reward: u64,
    /// Relay credit amount = `task_reward * RELAY_FEE_FRACTION / 100`.
    pub relay_credit: u64,
    /// True once the credit has been issued to `relay_peer`.
    pub credited: bool,
}

impl RelayRecord {
    /// Create a new relay record. `relay_credit` is computed automatically.
    #[allow(deprecated)]
    pub fn new(task_id: impl Into<String>, relay_peer: impl Into<String>, task_reward: u64) -> Self {
        let relay_credit = task_reward * RELAY_FEE_FRACTION / 100;
        Self {
            task_id: task_id.into(),
            relay_peer: relay_peer.into(),
            task_reward,
            relay_credit,
            credited: false,
        }
    }

    /// Mark the relay credit as issued and return the credit amount.
    ///
    /// Returns `None` if already credited (idempotent guard).
    pub fn issue_credit(&mut self) -> Option<u64> {
        if self.credited {
            return None;
        }
        self.credited = true;
        Some(self.relay_credit)
    }
}

/// In-memory store for relay records.
///
/// Production callers wire `issue_credit_callback` to the Economic Ledger so
/// credits are persisted.  Tests use the in-memory store directly.
#[derive(Debug, Default)]
pub struct RelayLedger {
    records: Vec<RelayRecord>,
}

impl RelayLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a relay record for `task_id` relayed by `relay_peer`.
    pub fn record_relay(&mut self, task_id: impl Into<String>, relay_peer: impl Into<String>, task_reward: u64) {
        self.records.push(RelayRecord::new(task_id, relay_peer, task_reward));
    }

    /// Called after APS acceptance for `task_id`.
    ///
    /// Issues relay credit if `task_id` has a pending relay record.
    /// Returns `Some((relay_peer, credit_amount))` when credit is issued.
    /// Returns `None` when no relay record exists or credit was already issued.
    pub fn on_task_accepted(&mut self, task_id: &str) -> Option<(String, u64)> {
        for rec in &mut self.records {
            if rec.task_id == task_id {
                if let Some(amount) = rec.issue_credit() {
                    return Some((rec.relay_peer.clone(), amount));
                }
                return None;
            }
        }
        None
    }

    /// Return a reference to all records (for inspection / serialization).
    pub fn records(&self) -> &[RelayRecord] {
        &self.records
    }
}

#[cfg(test)]
#[allow(deprecated)]
mod tests {
    use super::*;

    /// 25-B: relay task completion with APS acceptance → relay credit issued.
    #[test]
    fn test_relay_credit_after_acceptance() {
        let mut ledger = RelayLedger::new();
        ledger.record_relay("task-abc", "peer-relay-1", 1_000_000);

        let result = ledger.on_task_accepted("task-abc");
        assert!(result.is_some(), "credit must be issued after acceptance");
        let (peer, amount) = result.unwrap();
        assert_eq!(peer, "peer-relay-1");
        // 5% of 1_000_000
        assert_eq!(amount, 50_000);
        // Record should now be marked as credited.
        assert!(ledger.records()[0].credited);
    }

    /// 25-B: relay task fails APS (on_task_accepted never called) → no relay credit.
    #[test]
    fn test_relay_no_credit_before_acceptance() {
        let mut ledger = RelayLedger::new();
        ledger.record_relay("task-xyz", "peer-relay-2", 2_000_000);

        // APS failed — on_task_accepted is NOT called.
        // Verify the record exists but is not credited.
        assert!(!ledger.records()[0].credited, "no credit before APS acceptance");

        // Calling on a different task ID also returns None.
        let result = ledger.on_task_accepted("task-different");
        assert!(result.is_none());
        assert!(!ledger.records()[0].credited);
    }

    #[test]
    fn test_relay_credit_idempotent() {
        let mut ledger = RelayLedger::new();
        ledger.record_relay("task-idem", "peer-relay-3", 500_000);
        let first = ledger.on_task_accepted("task-idem");
        let second = ledger.on_task_accepted("task-idem");
        assert!(first.is_some());
        assert!(second.is_none(), "second call must not issue duplicate credit");
    }

    #[test]
    fn test_relay_fee_fraction_constant() {
        assert_eq!(RELAY_FEE_FRACTION, 5);
        let rec = RelayRecord::new("t1", "peer", 10_000_000);
        assert_eq!(rec.relay_credit, 500_000);
    }

    /// 30 — verify on_task_accepted is callable from the dispatch path without panics.
    ///
    /// Simulates the pattern used in p2p_dispatch: record a relay, then call
    /// on_task_accepted (as dispatch does after reconciliation passes) and verify
    /// the returned credit can be fed to a credit ledger without error.
    #[test]
    fn test_relay_wired_to_execution() {
        let mut ledger = RelayLedger::new();
        let task_reward = 500 * urace_economics::UNIT;
        ledger.record_relay("dispatch-task-1", "relay-peer-X", task_reward);

        // Simulate: reconciliation passed → call on_task_accepted.
        let result = ledger.on_task_accepted("dispatch-task-1");
        assert!(result.is_some(), "on_task_accepted must return Some after APS acceptance");

        let (relay_peer, credit_amount) = result.unwrap();
        assert_eq!(relay_peer, "relay-peer-X");
        // 5% of task_reward
        assert_eq!(credit_amount, task_reward * RELAY_FEE_FRACTION / 100);
        // Verify the amount is a valid i64 (no truncation) — safe to pass to credit_ledger.credit()
        assert!(credit_amount <= i64::MAX as u64, "credit_amount must fit in i64");
    }

    #[test]
    fn test_relay_reward_volume_based() {
        assert_eq!(relay_reward(1000, 10, 0.05), 500);
    }

    #[test]
    fn test_relay_reward_zero_borrows() {
        assert_eq!(relay_reward(1000, 0, 0.05), 0);
    }

    #[test]
    fn test_relay_reward_rate_applied() {
        assert_eq!(relay_reward(500, 4, 1.0), 2000);
    }
}
