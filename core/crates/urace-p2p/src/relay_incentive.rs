//! 25-B — Relay incentive: peer credit for successful task relay.
//!
//! When Peer A relays a work request to Peer B and Peer B completes it
//! successfully (APS-accepted), Peer A earns a small relay credit.
//!
//! Credit is issued via the Economic Ledger after APS acceptance — never before.
//! This mirrors the ECO-01 invariant: `score_delta > 0` required before mint.

use serde::{Deserialize, Serialize};
use urace_types::EconomyScope;

/// Fraction of the task reward paid to relay peers (3 % total, split N ways for N hops).
/// Stored as an integer: `relay_credit = task_reward * RELAY_FEE_FRACTION / 100`.
#[deprecated(
    since = "0.11.0",
    note = "use relay_reward() with borrow_price × volume"
)]
pub const RELAY_FEE_FRACTION: u64 = 3;

/// A single hop in a multi-hop relay path.
///
/// `signature_stub` is a placeholder for a future cryptographic receipt proving
/// this peer genuinely forwarded the message. Without per-hop receipts, inflating
/// hop count is detectable only economically (more hops → smaller per-hop share).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RelayHop {
    pub peer_id: String,
    /// Reserved for multi-sig relay receipt (future implementation).
    pub signature_stub: String,
}

/// Ordered sequence of relay hops for a single borrow request.
///
/// The 3 % relay fee is split evenly across all hops — adding phantom hops
/// reduces each peer's share, closing the economic incentive for hop inflation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct RelayPath {
    pub hops: Vec<RelayHop>,
}

impl RelayPath {
    pub fn new(hops: Vec<RelayHop>) -> Self {
        Self { hops }
    }

    /// Fee paid to each hop: total_relay_fee / N (integer division; dust goes to first hop).
    ///
    /// Returns 0 per hop when the path is empty (direct call, no relay fee).
    pub fn fee_per_hop(&self, total_relay_fee: u64) -> u64 {
        let n = self.hops.len() as u64;
        if n == 0 {
            return 0;
        }
        total_relay_fee / n
    }

    /// All per-hop payouts: `(peer_id, amount)`.
    ///
    /// Dust from integer division is added to the first hop's payout.
    pub fn hop_payouts(&self, total_relay_fee: u64) -> Vec<(String, u64)> {
        let n = self.hops.len() as u64;
        if n == 0 {
            return vec![];
        }
        let base = total_relay_fee / n;
        let dust = total_relay_fee - base * n;
        self.hops
            .iter()
            .enumerate()
            .map(|(i, hop)| {
                let amount = if i == 0 { base + dust } else { base };
                (hop.peer_id.clone(), amount)
            })
            .collect()
    }

    /// Scope-gated hop payouts.
    ///
    /// `EconomyScope::Required` → same as [`hop_payouts`].
    /// `EconomyScope::MetaOnly` → UCR fee is zero on every hop (no relay fee on free rail).
    /// Peer IDs are still returned so callers can credit rep_meta via [`G4`] separately.
    pub fn hop_payouts_scoped(
        &self,
        total_relay_fee: u64,
        scope: EconomyScope,
    ) -> Vec<(String, u64)> {
        match scope {
            EconomyScope::Required => self.hop_payouts(total_relay_fee),
            EconomyScope::MetaOnly => self
                .hops
                .iter()
                .map(|h| (h.peer_id.clone(), 0u64))
                .collect(),
        }
    }
}

/// Volume-based relay reward for peers that relay borrow requests.
///
/// `borrow_price_ucr` × `borrows_relayed` × `rate`.
pub fn relay_reward(borrow_price_ucr: u64, borrows_relayed: u64, rate: f64) -> u64 {
    (borrow_price_ucr as f64 * borrows_relayed as f64 * rate).round() as u64
}

/// Scope-gated volume reward. MetaOnly returns 0; Required computes as before.
pub fn relay_reward_scoped(
    borrow_price_ucr: u64,
    borrows_relayed: u64,
    rate: f64,
    scope: EconomyScope,
) -> u64 {
    match scope {
        EconomyScope::Required => relay_reward(borrow_price_ucr, borrows_relayed, rate),
        EconomyScope::MetaOnly => 0,
    }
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
    /// Always 0 when `scope == MetaOnly` (A8 scope-gated relay fee).
    pub relay_credit: u64,
    /// True once the credit has been issued to `relay_peer`.
    pub credited: bool,
    /// Dual-rail scope. MetaOnly skips UCR credit issuance entirely.
    #[serde(default)]
    pub scope: EconomyScope,
}

impl RelayRecord {
    /// Create a new relay record. `relay_credit` is computed automatically.
    ///
    /// Equivalent to `new_scoped(.., EconomyScope::Required)` for back-compat.
    #[allow(deprecated)]
    pub fn new(
        task_id: impl Into<String>,
        relay_peer: impl Into<String>,
        task_reward: u64,
    ) -> Self {
        Self::new_scoped(task_id, relay_peer, task_reward, EconomyScope::Required)
    }

    /// Scope-aware constructor. MetaOnly zeroes `relay_credit`.
    #[allow(deprecated)]
    pub fn new_scoped(
        task_id: impl Into<String>,
        relay_peer: impl Into<String>,
        task_reward: u64,
        scope: EconomyScope,
    ) -> Self {
        let relay_credit = match scope {
            EconomyScope::Required => task_reward * RELAY_FEE_FRACTION / 100,
            EconomyScope::MetaOnly => 0,
        };
        Self {
            task_id: task_id.into(),
            relay_peer: relay_peer.into(),
            task_reward,
            relay_credit,
            credited: false,
            scope,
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
    ///
    /// Defaults to `EconomyScope::Required`; use [`record_relay_scoped`] for free-rail.
    pub fn record_relay(
        &mut self,
        task_id: impl Into<String>,
        relay_peer: impl Into<String>,
        task_reward: u64,
    ) {
        self.records
            .push(RelayRecord::new(task_id, relay_peer, task_reward));
    }

    /// Scope-aware relay record registration. MetaOnly gets zero UCR credit.
    pub fn record_relay_scoped(
        &mut self,
        task_id: impl Into<String>,
        relay_peer: impl Into<String>,
        task_reward: u64,
        scope: EconomyScope,
    ) {
        self.records.push(RelayRecord::new_scoped(
            task_id,
            relay_peer,
            task_reward,
            scope,
        ));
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
        // 3% of 1_000_000
        assert_eq!(amount, 30_000);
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
        assert!(
            !ledger.records()[0].credited,
            "no credit before APS acceptance"
        );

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
        assert!(
            second.is_none(),
            "second call must not issue duplicate credit"
        );
    }

    #[test]
    fn test_relay_fee_fraction_constant() {
        assert_eq!(RELAY_FEE_FRACTION, 3);
        let rec = RelayRecord::new("t1", "peer", 10_000_000);
        assert_eq!(rec.relay_credit, 300_000);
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
        assert!(
            result.is_some(),
            "on_task_accepted must return Some after APS acceptance"
        );

        let (relay_peer, credit_amount) = result.unwrap();
        assert_eq!(relay_peer, "relay-peer-X");
        // 3% of task_reward
        assert_eq!(credit_amount, task_reward * RELAY_FEE_FRACTION / 100);
        // Verify the amount is a valid i64 (no truncation) — safe to pass to credit_ledger.credit()
        assert!(
            credit_amount <= i64::MAX as u64,
            "credit_amount must fit in i64"
        );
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

    #[test]
    fn relay_path_single_hop_gets_full_fee() {
        let path = RelayPath::new(vec![RelayHop {
            peer_id: "p1".into(),
            signature_stub: "".into(),
        }]);
        assert_eq!(path.fee_per_hop(300), 300);
        let payouts = path.hop_payouts(300);
        assert_eq!(payouts, vec![("p1".to_string(), 300)]);
    }

    #[test]
    fn relay_path_three_hops_split_evenly() {
        let path = RelayPath::new(vec![
            RelayHop {
                peer_id: "p1".into(),
                signature_stub: "".into(),
            },
            RelayHop {
                peer_id: "p2".into(),
                signature_stub: "".into(),
            },
            RelayHop {
                peer_id: "p3".into(),
                signature_stub: "".into(),
            },
        ]);
        // 300 / 3 = 100 each, no dust
        assert_eq!(path.fee_per_hop(300), 100);
        let payouts = path.hop_payouts(300);
        assert_eq!(payouts[0], ("p1".to_string(), 100));
        assert_eq!(payouts[1], ("p2".to_string(), 100));
        assert_eq!(payouts[2], ("p3".to_string(), 100));
    }

    #[test]
    fn relay_path_dust_goes_to_first_hop() {
        // 10 / 3 = 3 each, dust=1 → first hop gets 4
        let path = RelayPath::new(vec![
            RelayHop {
                peer_id: "p1".into(),
                signature_stub: "".into(),
            },
            RelayHop {
                peer_id: "p2".into(),
                signature_stub: "".into(),
            },
            RelayHop {
                peer_id: "p3".into(),
                signature_stub: "".into(),
            },
        ]);
        let payouts = path.hop_payouts(10);
        assert_eq!(payouts[0].1, 4);
        assert_eq!(payouts[1].1, 3);
        assert_eq!(payouts[2].1, 3);
        let total: u64 = payouts.iter().map(|(_, a)| a).sum();
        assert_eq!(total, 10);
    }

    #[test]
    fn relay_path_empty_returns_zero_and_no_payouts() {
        let path = RelayPath::default();
        assert_eq!(path.fee_per_hop(300), 0);
        assert!(path.hop_payouts(300).is_empty());
    }

    // ── A8: scope-gated relay fee ─────────────────────────────────────────────
    #[test]
    fn a8_required_scope_pays_full_fee() {
        let path = RelayPath::new(vec![
            RelayHop {
                peer_id: "p1".into(),
                signature_stub: "".into(),
            },
            RelayHop {
                peer_id: "p2".into(),
                signature_stub: "".into(),
            },
        ]);
        let payouts = path.hop_payouts_scoped(300, EconomyScope::Required);
        let total: u64 = payouts.iter().map(|(_, a)| a).sum();
        assert_eq!(total, 300);
    }

    #[test]
    fn a8_metaonly_scope_zeroes_fee_per_hop() {
        let path = RelayPath::new(vec![
            RelayHop {
                peer_id: "p1".into(),
                signature_stub: "".into(),
            },
            RelayHop {
                peer_id: "p2".into(),
                signature_stub: "".into(),
            },
        ]);
        let payouts = path.hop_payouts_scoped(300, EconomyScope::MetaOnly);
        // Peer IDs preserved for off-chain rep crediting; UCR amount is 0.
        assert_eq!(payouts.len(), 2);
        assert_eq!(payouts[0].0, "p1");
        assert_eq!(payouts[1].0, "p2");
        assert_eq!(payouts[0].1, 0);
        assert_eq!(payouts[1].1, 0);
    }

    #[test]
    fn a8_relay_record_metaonly_zero_credit() {
        let rec = RelayRecord::new_scoped("t1", "peer-A", 10_000_000, EconomyScope::MetaOnly);
        assert_eq!(rec.relay_credit, 0);
        assert_eq!(rec.scope, EconomyScope::MetaOnly);
    }

    #[test]
    fn a8_relay_record_required_scope_credits_three_percent() {
        let rec = RelayRecord::new_scoped("t1", "peer-A", 10_000_000, EconomyScope::Required);
        assert_eq!(rec.relay_credit, 300_000);
        assert_eq!(rec.scope, EconomyScope::Required);
    }

    #[test]
    fn a8_ledger_metaonly_relay_records_but_issues_zero() {
        let mut ledger = RelayLedger::new();
        ledger.record_relay_scoped("meta-task", "peer-X", 5_000_000, EconomyScope::MetaOnly);
        let result = ledger.on_task_accepted("meta-task");
        // Record exists and acceptance still fires, but the amount is 0.
        assert!(result.is_some());
        let (peer, amount) = result.unwrap();
        assert_eq!(peer, "peer-X");
        assert_eq!(amount, 0);
    }

    #[test]
    fn a8_relay_reward_scoped_metaonly_is_zero() {
        assert_eq!(
            relay_reward_scoped(1000, 10, 0.05, EconomyScope::MetaOnly),
            0
        );
        assert_eq!(
            relay_reward_scoped(1000, 10, 0.05, EconomyScope::Required),
            500
        );
    }

    #[test]
    fn a8_backcompat_record_defaults_to_required_scope() {
        let rec = RelayRecord::new("t1", "peer", 1_000_000);
        assert_eq!(rec.scope, EconomyScope::Required);
        assert_eq!(rec.relay_credit, 30_000);
    }

    #[test]
    fn relay_path_more_hops_reduces_per_hop_share() {
        // Economic sybil deterrent: adding hops reduces each hop's earnings.
        let total_fee = 300u64;
        let one_hop = RelayPath::new(vec![RelayHop {
            peer_id: "p1".into(),
            signature_stub: "".into(),
        }]);
        let three_hop = RelayPath::new(vec![
            RelayHop {
                peer_id: "p1".into(),
                signature_stub: "".into(),
            },
            RelayHop {
                peer_id: "p2".into(),
                signature_stub: "".into(),
            },
            RelayHop {
                peer_id: "p3".into(),
                signature_stub: "".into(),
            },
        ]);
        assert!(one_hop.fee_per_hop(total_fee) > three_hop.fee_per_hop(total_fee));
    }
}
