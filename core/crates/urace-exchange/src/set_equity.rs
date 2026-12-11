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

use crate::feature_equity::FeatureEquityLedger;
use crate::feature_set::FeatureSet;
use urace_work::work_market::WorkMarket;

/// Default borrow price (UCR) when no declared price or market data exists.
const DEFAULT_ATOM_BORROW_PRICE: u64 = 1_000;

pub struct SetEquityLedger {
    pub atom_ledger: Arc<FeatureEquityLedger>,
    pub market: Arc<WorkMarket>,
    /// atom_id → declared borrow price in UCR.
    declared_prices: DashMap<String, u64>,
    /// atom_id → capability string (needed to query market clearing price).
    atom_capabilities: DashMap<String, String>,
}

impl SetEquityLedger {
    pub fn new(atom_ledger: Arc<FeatureEquityLedger>, market: Arc<WorkMarket>) -> Self {
        Self {
            atom_ledger,
            market,
            declared_prices: DashMap::new(),
            atom_capabilities: DashMap::new(),
        }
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
