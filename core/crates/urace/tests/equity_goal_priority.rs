//! Sprint 182 — equity-goal priority and single-node market fallback tests.

use urace_goals::goal::{current_unix_secs, Goal, GoalStatus};
use urace_goals::{AutoGoalEngine, GoalStore};
use urace_work::work_market::WorkMarket;
use urace_work::work_policy::WorkPolicy;
use urace_work::{WorkBid, WorkTask};

fn pending_goal(id: &str, scope: &str, priority: u8) -> Goal {
    Goal {
        goal_id: id.to_owned(),
        title: format!("test goal {id}"),
        scope: scope.to_owned(),
        status: GoalStatus::Pending,
        created_at: "epoch-0".to_owned(),
        completed_at: None,
        score_delta: None,
        updated_at_secs: current_unix_secs(),
        pass_count: 0,
        priority,
        ..Default::default()
    }
}

#[test]
fn feature_borrow_boosts_goal_priority() {
    let store = GoalStore::in_memory();
    store.create(pending_goal("g1", "coverage", 50)).unwrap();

    let engine = AutoGoalEngine::new();
    engine.handle_feature_borrowed(&["coverage".to_owned()], &store);

    // Goal priority must be 65 (50 + 15).
    let goal = store.get("g1").expect("goal must exist");
    assert_eq!(
        goal.priority, 65,
        "borrow should boost priority by 15, got {}",
        goal.priority
    );
}

#[test]
fn single_node_market_price_fallback() {
    let market = WorkMarket::new(WorkPolicy {
        require_authority_check: false,
        governance_budget_threshold: i64::MAX,
        max_budget_ucr: i64::MAX,
        ..WorkPolicy::default()
    });
    market
        .post_task(
            WorkTask {
                task_id: "task-snf-1".to_owned(),
                required_capabilities: vec!["test-cap".to_owned()],
                budget_ucr: 1_000_000,
                posted_at: "2026-01-01T00:00:00Z".to_owned(),
                poster_peer_id: "poster".to_owned(),
                economy_scope: urace_types::EconomyScope::default(),
            },
            false,
        )
        .unwrap();
    market
        .submit_bid(WorkBid {
            bid_id: "bid-snf-1".to_owned(),
            executor_peer_id: "peer-1".to_owned(),
            task_id: "task-snf-1".to_owned(),
            bid_price_ucr: 100,
            capabilities: vec!["test-cap".to_owned()],
            submitted_at: "2026-01-01T00:01:00Z".to_owned(),
            economy_scope: urace_types::EconomyScope::default(),
        })
        .unwrap();
    let price = market.market_clearing_price("test-cap");
    assert!(price.is_some(), "single-node: must return Some with 1 bid");
    let p = price.unwrap();
    assert!(
        (p - 100.0).abs() < 1.0,
        "geometric mean of [100] = 100.0, got {p}"
    );
}
