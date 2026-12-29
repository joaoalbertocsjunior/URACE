//! Market price instance tests (Cycle 35 — Sprint 258).

use urace_types::{WorkBid, WorkTask};
use urace_work::work_market::WorkMarket;
use urace_work::work_policy::WorkPolicy;

fn open_policy() -> WorkPolicy {
    WorkPolicy {
        max_budget_ucr: 10_000_000,
        governance_budget_threshold: i64::MAX,
        require_authority_check: false,
        allowed_scopes: vec![],
        max_concurrent_jobs: 100,
    }
}

fn make_task(id: &str, capability: &str) -> WorkTask {
    WorkTask {
        task_id: id.to_owned(),
        required_capabilities: vec![capability.to_owned()],
        budget_ucr: 1_000_000,
        posted_at: "2026-01-01T00:00:00Z".to_owned(),
        poster_peer_id: "poster-peer".to_owned(),
        economy_scope: urace_types::EconomyScope::default(),
    }
}

fn make_bid(bid_id: &str, task_id: &str, capability: &str, price: i64) -> WorkBid {
    WorkBid {
        bid_id: bid_id.to_owned(),
        executor_peer_id: format!("peer-{bid_id}"),
        task_id: task_id.to_owned(),
        bid_price_ucr: price,
        capabilities: vec![capability.to_owned()],
        submitted_at: "2026-01-01T00:01:00Z".to_owned(),
        economy_scope: urace_types::EconomyScope::default(),
    }
}

#[test]
fn market_price_returns_none_with_no_bids() {
    let market = WorkMarket::new(open_policy());
    assert_eq!(market.market_clearing_price("code-gen"), None);
}

#[test]
fn market_price_returns_median_with_bids() {
    let market = WorkMarket::new(open_policy());
    // Need >=3 bids for median (geometric mean for <3, None for 0).
    let prices = [100i64, 200, 300];
    for (i, &price) in prices.iter().enumerate() {
        let tid = format!("t-mpi-{i}");
        market
            .post_task(make_task(&tid, "code-gen"), false)
            .unwrap();
        market
            .submit_bid(make_bid(&format!("b{i}"), &tid, "code-gen", price))
            .unwrap();
    }
    let price = market
        .market_clearing_price("code-gen")
        .expect("must return Some with 3 bids");
    // Median of [100, 200, 300] is 200.
    assert!(
        (price - 200.0).abs() < 1.0,
        "expected median ~200, got {price}"
    );
}
