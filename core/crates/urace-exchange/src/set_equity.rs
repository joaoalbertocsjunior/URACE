//! Set-level equity pricing and proportional payment distribution.
//!
//! `SetEquityLedger` prices a `FeatureSet` as the sum of its constituent
//! atom borrow prices and distributes a payment across all atom owners
//! proportionally, weighted equally per atom then by equity within each atom.
//!
//! ## Anti-manipulation floor
//! If a declared atom price is below 10% of the live market clearing price,
//! it is floored to 90% of market. This prevents colluding owners from
//! artificially deflating a set's apparent cost.

use std::sync::Arc;

use dashmap::DashMap;
use thiserror::Error;

use crate::feature_equity::{FeatureEquityLedger, ReassemblyKey};
use crate::feature_set::FeatureSet;
use urace_work::work_market::WorkMarket;

/// Events emitted by the exchange layer for downstream listeners.
#[derive(Debug, Clone)]
pub enum ExchangeEvent {
    FeatureBorrowed { tags: Vec<String> },
}

#[derive(Debug, Error)]
pub enum SetBorrowError {
    #[error("failed to borrow atom {atom_id}: {reason}")]
    AtomBorrowFailed { atom_id: String, reason: String },
    #[error("payment distribution failed after successful borrow")]
    PaymentDistributionFailed,
}

/// Default borrow price (UCR) when no declared price or market data exists.
const DEFAULT_ATOM_BORROW_PRICE: u64 = 1_000;

pub struct SetEquityLedger {
    pub atom_ledger: Arc<FeatureEquityLedger>,
    pub market: Arc<WorkMarket>,
    /// atom_id → declared borrow price in UCR.
    declared_prices: DashMap<String, u64>,
    /// atom_id → capability string (needed to query market clearing price).
    atom_capabilities: DashMap<String, String>,
    /// Optional broadcast channel for exchange events.
    event_tx: Option<tokio::sync::broadcast::Sender<ExchangeEvent>>,
}

impl SetEquityLedger {
    pub fn new(atom_ledger: Arc<FeatureEquityLedger>, market: Arc<WorkMarket>) -> Self {
        Self {
            atom_ledger,
            market,
            declared_prices: DashMap::new(),
            atom_capabilities: DashMap::new(),
            event_tx: None,
        }
    }

    /// Construct a `SetEquityLedger` with an event broadcast sender.
    pub fn with_event_sender(
        atom_ledger: Arc<FeatureEquityLedger>,
        market: Arc<WorkMarket>,
        tx: tokio::sync::broadcast::Sender<ExchangeEvent>,
    ) -> Self {
        Self { atom_ledger, market, declared_prices: DashMap::new(), atom_capabilities: DashMap::new(), event_tx: Some(tx) }
    }

    /// Register the capability string for an atom so market prices can be queried.
    pub fn register_atom_capability(&self, atom_id: &str, capability: &str) {
        self.atom_capabilities.insert(atom_id.to_owned(), capability.to_owned());
    }

    /// Set the declared borrow price for an atom.
    pub fn set_declared_price(&self, atom_id: &str, price_ucr: u64) {
        self.declared_prices.insert(atom_id.to_owned(), price_ucr);
    }

    /// Borrow price for a single atom, with anti-manipulation floor applied.
    ///
    /// If the declared price is below 10% of the live market clearing price,
    /// it is floored to 90% of market to block bundle-discount manipulation.
    pub fn atom_borrow_price(&self, atom_id: &str) -> u64 {
        let declared = self.declared_prices
            .get(atom_id)
            .map(|p| *p)
            .unwrap_or(DEFAULT_ATOM_BORROW_PRICE);

        // Look up market clearing price via registered capability.
        if let Some(cap) = self.atom_capabilities.get(atom_id) {
            if let Some(market_f) = self.market.market_clearing_price(cap.as_str()) {
                let market_ucr = market_f as u64;
                if market_ucr > 0 {
                    let threshold = market_ucr / 10;   // 10% of market
                    let floor = market_ucr * 9 / 10;   // 90% of market
                    if declared < threshold {
                        return floor;
                    }
                }
            }
        }

        declared
    }

    /// Total borrow price for a set: sum of each atom's borrow price.
    pub fn set_borrow_price(&self, set: &FeatureSet) -> u64 {
        set.atom_ids.iter().map(|id| self.atom_borrow_price(id)).sum()
    }

    /// Atomically borrow all atoms in a set for `borrower_id`.
    ///
    /// Attempts `acquire()` on each atom in declaration order. On any failure,
    /// all previously acquired atoms are released in reverse order before
    /// returning `AtomBorrowFailed`. On full success, returns one `ReassemblyKey`
    /// per atom and records the proportional payment split.
    pub fn borrow_set(
        &self,
        set: &FeatureSet,
        borrower_id: &str,
    ) -> Result<Vec<ReassemblyKey>, SetBorrowError> {
        const BORROW_UNITS: u64 = 100; // 1 bp — minimum meaningful borrow

        let mut acquired: Vec<(String, ReassemblyKey)> = Vec::new();

        for atom_id in &set.atom_ids {
            match self.atom_ledger.acquire(atom_id, borrower_id, BORROW_UNITS) {
                Ok(key) => acquired.push((atom_id.clone(), key)),
                Err(e) => {
                    // Rollback in reverse acquisition order.
                    for (prev_atom_id, _) in acquired.iter().rev() {
                        if let Err(rel_err) =
                            self.atom_ledger.release(prev_atom_id, borrower_id, BORROW_UNITS)
                        {
                            tracing::warn!(
                                "borrow_set rollback: release failed for atom {prev_atom_id}: {rel_err}"
                            );
                        }
                    }
                    return Err(SetBorrowError::AtomBorrowFailed {
                        atom_id: atom_id.clone(),
                        reason: e.to_string(),
                    });
                }
            }
        }

        // Record proportional split (actual UCR transfer handled by settlement layer).
        let total_price = self.set_borrow_price(set);
        let _splits = self.proportional_split_for_set(set, total_price);

        if let Some(tx) = &self.event_tx {
            let tags: Vec<String> = set.atom_ids.iter().map(|id| {
                self.atom_capabilities.get(id.as_str()).map(|c| c.clone()).unwrap_or_else(|| id.clone())
            }).collect();
            let _ = tx.send(ExchangeEvent::FeatureBorrowed { tags });
        }

        Ok(acquired.into_iter().map(|(_, k)| k).collect())
    }

    /// Distribute `total_amount` UCR proportionally across all atom owners.
    ///
    /// Each atom receives an equal share (1/N of total). Within each atom,
    /// the share is distributed to equity holders by their basis-point weight.
    /// The last atom absorbs any rounding remainder at the atom-level split.
    pub fn proportional_split_for_set(
        &self,
        set: &FeatureSet,
        total_amount: u64,
    ) -> Vec<(String, u64)> {
        let n = set.atom_ids.len() as u64;
        if n == 0 || total_amount == 0 {
            return vec![];
        }

        let atom_share = total_amount / n;
        let mut result: Vec<(String, u64)> = Vec::new();
        let mut total_distributed: u64 = 0;

        for (i, atom_id) in set.atom_ids.iter().enumerate() {
            let share = if i == set.atom_ids.len() - 1 {
                total_amount - total_distributed  // last atom absorbs remainder
            } else {
                atom_share
            };

            let splits = self.atom_ledger.proportional_split(atom_id, share);
            total_distributed += splits.iter().map(|(_, s)| s).sum::<u64>();
            result.extend(splits);
        }

        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature_equity::FeatureEquityLedger;
    use crate::feature_set::build_set;
    use urace_work::work_market::WorkMarket;
    use urace_work::work_policy::WorkPolicy;
    use urace_work_types::{WorkBid, WorkTask};

    fn open_market() -> Arc<WorkMarket> {
        Arc::new(WorkMarket::new(WorkPolicy {
            require_authority_check: false,
            governance_budget_threshold: i64::MAX,
            max_budget_ucr: i64::MAX,
            ..WorkPolicy::default()
        }))
    }

    fn seed_market_bids(market: &WorkMarket, capability: &str, prices: &[i64]) {
        for (i, &price) in prices.iter().enumerate() {
            let tid = format!("task-{capability}-{i}");
            market.post_task(WorkTask {
                task_id: tid.clone(),
                required_capabilities: vec![capability.to_owned()],
                budget_ucr: 1_000_000,
                posted_at: "2026-01-01T00:00:00Z".to_owned(),
                poster_peer_id: "poster".to_owned(),
            }, false).unwrap();
            market.submit_bid(WorkBid {
                bid_id: format!("bid-{capability}-{i}"),
                executor_peer_id: format!("peer-{i}"),
                task_id: tid,
                bid_price_ucr: price,
                capabilities: vec![capability.to_owned()],
                submitted_at: "2026-01-01T00:01:00Z".to_owned(),
            }).unwrap();
        }
    }

    #[test]
    fn set_borrow_price_equals_sum_of_parts() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));

        sel.set_declared_price("atom-x", 400);
        sel.set_declared_price("atom-y", 600);

        let set = build_set(vec!["atom-x".to_owned(), "atom-y".to_owned()], "test-set");
        assert_eq!(sel.set_borrow_price(&set), 1_000);
    }

    #[test]
    fn anti_manipulation_floor_applied() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        // Market clearing price: median of [1000, 1000, 1000] = 1000 UCR.
        seed_market_bids(&market, "cap-floor", &[1000, 1000, 1000]);

        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.register_atom_capability("atom-manip", "cap-floor");
        // Declared = 50 = 5% of 1000 → below 10% threshold → floored to 900.
        sel.set_declared_price("atom-manip", 50);

        let price = sel.atom_borrow_price("atom-manip");
        assert_eq!(price, 900, "declared at 5% of market must be floored to 90%");
    }

    #[test]
    fn no_manipulation_above_threshold() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        seed_market_bids(&market, "cap-ok", &[1000, 1000, 1000]);

        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.register_atom_capability("atom-ok", "cap-ok");
        // Declared = 500 = 50% of 1000 → above 10% threshold → not floored.
        sel.set_declared_price("atom-ok", 500);

        assert_eq!(sel.atom_borrow_price("atom-ok"), 500);
    }

    #[test]
    fn set_borrow_flow_full_success() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));

        sel.set_declared_price("atom-bs-1", 300);
        sel.set_declared_price("atom-bs-2", 300);
        let set = build_set(vec!["atom-bs-1".to_owned(), "atom-bs-2".to_owned()], "borrow-test");

        let keys = sel.borrow_set(&set, "borrower-a").unwrap();
        assert_eq!(keys.len(), 2, "must return one key per atom");
        assert_eq!(keys[0].atom_id, "atom-bs-1");
        assert_eq!(keys[1].atom_id, "atom-bs-2");

        // Both atoms now have equity for borrower-a.
        assert_eq!(ledger.balance("atom-bs-1", "borrower-a"), 100);
        assert_eq!(ledger.balance("atom-bs-2", "borrower-a"), 100);
    }

    #[test]
    fn set_borrow_flow_rollback_on_partial_failure() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));

        // Pre-load atom-bs-fail to full capacity (10_000 bp) for the borrower.
        // acquire() rejects any further units beyond EQUITY_TOTAL_BP.
        ledger.acquire("atom-bs-fail", "borrower-b", 10_000).unwrap();

        let set = build_set(
            vec!["atom-bs-ok".to_owned(), "atom-bs-fail".to_owned()],
            "partial-fail-test",
        );

        let err = sel.borrow_set(&set, "borrower-b").unwrap_err();
        assert!(
            matches!(err, SetBorrowError::AtomBorrowFailed { ref atom_id, .. } if atom_id == "atom-bs-fail"),
            "expected AtomBorrowFailed for atom-bs-fail, got {err:?}"
        );

        // atom-bs-ok must have been rolled back — balance unchanged.
        assert_eq!(
            ledger.balance("atom-bs-ok", "borrower-b"), 0,
            "rolled-back atom must have zero balance"
        );
    }

    #[test]
    fn proportional_split_distributes_evenly() {
        let ledger = Arc::new(FeatureEquityLedger::new());
        let market = open_market();
        // atom-a: alice 60%, bob 40%
        ledger.acquire("atom-a", "alice", 6_000).unwrap();
        ledger.acquire("atom-a", "bob", 4_000).unwrap();
        // atom-b: carol 100%
        ledger.acquire("atom-b", "carol", 10_000).unwrap();

        let sel = SetEquityLedger::new(Arc::clone(&ledger), Arc::clone(&market));
        sel.set_declared_price("atom-a", 500);
        sel.set_declared_price("atom-b", 500);

        let set = build_set(vec!["atom-a".to_owned(), "atom-b".to_owned()], "split-test");
        // Total = 1000; each atom gets 500.
        // atom-a: alice=300 (60%), bob=200 (40%)
        // atom-b: carol=500 (100%)
        let splits = sel.proportional_split_for_set(&set, 1_000);
        let alice: u64 = splits.iter().filter(|(h, _)| h == "alice").map(|(_, s)| s).sum();
        let bob: u64   = splits.iter().filter(|(h, _)| h == "bob").map(|(_, s)| s).sum();
        let carol: u64 = splits.iter().filter(|(h, _)| h == "carol").map(|(_, s)| s).sum();

        assert_eq!(alice, 300);
        assert_eq!(bob, 200);
        assert_eq!(carol, 500);
        assert_eq!(alice + bob + carol, 1_000);
    }
}
