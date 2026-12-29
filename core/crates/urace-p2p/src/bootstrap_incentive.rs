//! 25-C — Bootstrap incentive: one-time reward for introducing new peers.
//!
//! When a bootstrap peer (seed node) introduces a new peer to the network, and
//! that new peer completes their first successful APS-accepted task, the
//! bootstrap peer earns a one-time introduction reward of `BOOTSTRAP_REWARD`.
//!
//! The reward is paid exactly once per new peer (idempotent).

use serde::{Deserialize, Serialize};

/// One-time introduction reward paid to the bootstrap peer: 100 × UNIT.
#[deprecated(
    since = "0.11.0",
    note = "use bootstrap_reward() with borrow_price × volume"
)]
pub const BOOTSTRAP_REWARD: u64 = 100 * urace_economics::UNIT;

/// Volume-based bootstrap reward for introducing peers to the network.
///
/// `borrow_price_ucr` × `introduced_peer_borrow_count` × `rate`.
pub fn bootstrap_reward(
    borrow_price_ucr: u64,
    introduced_peer_borrow_count: u64,
    rate: f64,
) -> u64 {
    (borrow_price_ucr as f64 * introduced_peer_borrow_count as f64 * rate).round() as u64
}

/// Record of a peer introduction by a bootstrap node.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IntroductionRecord {
    /// The newly introduced peer.
    pub new_peer: String,
    /// The bootstrap peer that introduced `new_peer`.
    pub introduced_by: String,
    /// True once the new peer has completed their first APS-accepted task.
    pub first_task_complete: bool,
}

impl IntroductionRecord {
    pub fn new(new_peer: impl Into<String>, introduced_by: impl Into<String>) -> Self {
        Self {
            new_peer: new_peer.into(),
            introduced_by: introduced_by.into(),
            first_task_complete: false,
        }
    }
}

/// In-memory store for peer introduction records.
///
/// Persisted alongside the peer address book in `state_dir/introductions.json`.
/// Production callers wire `on_first_task` to the Economic Ledger.
#[derive(Debug, Default)]
pub struct IntroductionLedger {
    records: Vec<IntroductionRecord>,
}

impl IntroductionLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record that `new_peer` was introduced to the network by `bootstrap_peer`.
    pub fn record_introduction(
        &mut self,
        new_peer: impl Into<String>,
        bootstrap_peer: impl Into<String>,
    ) {
        let new_peer = new_peer.into();
        // Avoid duplicate records for the same new peer.
        if self.records.iter().any(|r| r.new_peer == new_peer) {
            return;
        }
        self.records
            .push(IntroductionRecord::new(new_peer, bootstrap_peer));
    }

    /// Called after `new_peer` completes their first APS-accepted task.
    ///
    /// Returns `Some((bootstrap_peer, BOOTSTRAP_REWARD))` exactly once.
    /// Returns `None` if `new_peer` has no introduction record, or the reward
    /// was already paid (`first_task_complete = true`).
    ///
    /// For volume-based rewards use `bootstrap_reward()` and pass the amount to the caller.
    #[allow(deprecated)]
    pub fn on_first_task(&mut self, new_peer: &str) -> Option<(String, u64)> {
        for rec in &mut self.records {
            if rec.new_peer == new_peer {
                if rec.first_task_complete {
                    // Reward already paid — idempotent guard.
                    return None;
                }
                rec.first_task_complete = true;
                return Some((rec.introduced_by.clone(), BOOTSTRAP_REWARD));
            }
        }
        None
    }

    /// Return a reference to all introduction records.
    pub fn records(&self) -> &[IntroductionRecord] {
        &self.records
    }
}

#[cfg(test)]
#[allow(deprecated)]
mod tests {
    use super::*;

    /// 25-C: new peer completes first task → bootstrap peer credited once.
    #[test]
    fn test_bootstrap_reward_on_first_task() {
        let mut ledger = IntroductionLedger::new();
        ledger.record_introduction("new-peer-1", "bootstrap-node-A");

        let result = ledger.on_first_task("new-peer-1");
        assert!(
            result.is_some(),
            "bootstrap reward must be issued on first task"
        );
        let (bootstrap_peer, reward) = result.unwrap();
        assert_eq!(bootstrap_peer, "bootstrap-node-A");
        assert_eq!(reward, BOOTSTRAP_REWARD);
        assert_eq!(reward, 100 * 100_000_000);
        // Record should be marked complete.
        assert!(ledger.records()[0].first_task_complete);
    }

    /// 25-C: new peer completes second task → no second credit (idempotent).
    #[test]
    fn test_bootstrap_reward_idempotent() {
        let mut ledger = IntroductionLedger::new();
        ledger.record_introduction("new-peer-2", "bootstrap-node-B");

        let first = ledger.on_first_task("new-peer-2");
        let second = ledger.on_first_task("new-peer-2");

        assert!(first.is_some(), "first task must yield reward");
        assert!(
            second.is_none(),
            "second task must NOT yield a second reward"
        );
    }

    #[test]
    fn test_no_reward_for_unknown_peer() {
        let mut ledger = IntroductionLedger::new();
        let result = ledger.on_first_task("unknown-peer");
        assert!(result.is_none());
    }

    #[test]
    fn test_duplicate_introduction_ignored() {
        let mut ledger = IntroductionLedger::new();
        ledger.record_introduction("new-peer-3", "bootstrap-node-C");
        ledger.record_introduction("new-peer-3", "bootstrap-node-D"); // duplicate
                                                                      // Only one record kept; original bootstrap peer preserved.
        assert_eq!(ledger.records().len(), 1);
        assert_eq!(ledger.records()[0].introduced_by, "bootstrap-node-C");
    }

    #[test]
    fn test_bootstrap_reward_constant() {
        // UNIT = 100_000_000; reward must be exactly 100 * UNIT.
        assert_eq!(BOOTSTRAP_REWARD, 10_000_000_000);
    }

    #[test]
    fn test_bootstrap_reward_volume_based() {
        // default rate 0.01: 1000 × 5 × 0.01 = 50
        assert_eq!(bootstrap_reward(1000, 5, 0.01), 50);
    }

    #[test]
    fn test_bootstrap_reward_zero_borrows() {
        assert_eq!(bootstrap_reward(1000, 0, 0.01), 0);
    }

    #[test]
    fn test_bootstrap_reward_rate_applied() {
        // 1000 × 10 × 0.01 = 100
        assert_eq!(bootstrap_reward(1000, 10, 0.01), 100);
    }
}
