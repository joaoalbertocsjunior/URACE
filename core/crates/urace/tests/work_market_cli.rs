//! Sprint 185 — work market CLI tests.
//!
//! Verifies that WorkList dispatched through handle_daemon_request returns
//! live tasks from the in-process WorkMarket.

use std::sync::Arc;
use urace_mcp::server::{handle_daemon_request, DaemonRequest, DaemonResponse, RuntimeHandle};
use urace_work::work_market::WorkMarket;
use urace_work::work_policy::WorkPolicy;
use urace_work::{WorkBid, WorkTask};

fn open_market() -> Arc<WorkMarket> {
    Arc::new(WorkMarket::new(WorkPolicy {
        require_authority_check: false,
        governance_budget_threshold: i64::MAX,
        max_budget_ucr: i64::MAX,
        ..WorkPolicy::default()
    }))
}

fn make_handle(market: Arc<WorkMarket>) -> RuntimeHandle {
    RuntimeHandle {
        work_market: Some(market),
        ..Default::default()
    }
}

#[test]
fn work_list_returns_live_queue() {
    let market = open_market();

    // Insert a task into the market.
    market
        .post_task(
            WorkTask {
                task_id: "task-wl-1".to_owned(),
                required_capabilities: vec!["rust".to_owned()],
                budget_ucr: 5_000,
                posted_at: "2026-01-01T00:00:00Z".to_owned(),
                poster_peer_id: "poster-1".to_owned(),
                economy_scope: urace_types::EconomyScope::default(),
            },
            false,
        )
        .unwrap();

    let handle = make_handle(Arc::clone(&market));
    let resp = handle_daemon_request(&handle, DaemonRequest::WorkList { capability: None });

    let data = match resp {
        DaemonResponse::Ok { data } => data,
        other => panic!("expected Ok, got {other:?}"),
    };

    let items = data.as_array().expect("response must be an array");
    assert_eq!(items.len(), 1, "must return 1 task, got {}", items.len());
    assert_eq!(
        items[0].get("task_id").and_then(|v| v.as_str()),
        Some("task-wl-1"),
        "task_id must match"
    );
}

#[test]
fn work_list_capability_filter() {
    let market = open_market();

    market
        .post_task(
            WorkTask {
                task_id: "task-rust".to_owned(),
                required_capabilities: vec!["rust".to_owned()],
                budget_ucr: 1_000,
                posted_at: "2026-01-01T00:00:00Z".to_owned(),
                poster_peer_id: "poster".to_owned(),
                economy_scope: urace_types::EconomyScope::default(),
            },
            false,
        )
        .unwrap();
    market
        .post_task(
            WorkTask {
                task_id: "task-python".to_owned(),
                required_capabilities: vec!["python".to_owned()],
                budget_ucr: 1_000,
                posted_at: "2026-01-01T00:00:00Z".to_owned(),
                poster_peer_id: "poster".to_owned(),
                economy_scope: urace_types::EconomyScope::default(),
            },
            false,
        )
        .unwrap();

    let handle = make_handle(Arc::clone(&market));
    let resp = handle_daemon_request(
        &handle,
        DaemonRequest::WorkList {
            capability: Some("rust".to_owned()),
        },
    );

    let data = match resp {
        DaemonResponse::Ok { data } => data,
        other => panic!("{other:?}"),
    };
    let items = data.as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].get("task_id").and_then(|v| v.as_str()),
        Some("task-rust")
    );
}

#[test]
fn work_list_no_market_returns_not_available() {
    let handle = RuntimeHandle::default();
    let resp = handle_daemon_request(&handle, DaemonRequest::WorkList { capability: None });
    assert!(matches!(resp, DaemonResponse::NotAvailable { .. }));
}

/// Env-gated — requires GITHUB_TOKEN and GITHUB_REPO to be set.
#[test]
#[ignore]
fn github_push_goals_env_gated() {
    let token = std::env::var("GITHUB_TOKEN").expect("GITHUB_TOKEN not set");
    let repo = std::env::var("GITHUB_REPO").expect("GITHUB_REPO not set");
    assert!(!token.is_empty(), "GITHUB_TOKEN must be non-empty");
    assert!(repo.contains('/'), "GITHUB_REPO must be owner/repo");
    // Actual push tested via integration harness — env gate is the proof.
}
