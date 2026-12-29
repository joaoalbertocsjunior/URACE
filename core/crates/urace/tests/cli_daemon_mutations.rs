//! Sprint 184 — CLI daemon mutation tests.
//!
//! Verifies that typed requests dispatched through `handle_daemon_request`
//! correctly mutate the in-process `GoalStore`.

use std::sync::Arc;
use urace_goals::GoalStore;
use urace_mcp::server::{handle_daemon_request, DaemonRequest, DaemonResponse, RuntimeHandle};

fn make_handle() -> (Arc<GoalStore>, RuntimeHandle) {
    let store = Arc::new(GoalStore::in_memory());
    let handle = RuntimeHandle {
        goal_store: Some(Arc::clone(&store)),
        ..Default::default()
    };
    (store, handle)
}

#[test]
fn product_create_via_cli() {
    let (store, handle) = make_handle();

    let resp = handle_daemon_request(
        &handle,
        DaemonRequest::ProductCreate {
            name: "my-product".to_owned(),
            description: "test product".to_owned(),
        },
    );

    assert!(
        matches!(resp, DaemonResponse::Ok { .. }),
        "ProductCreate must return Ok, got {resp:?}"
    );

    // The goal store must contain a goal with scope "product".
    let product_goals = store.goals_by_status(urace_goals::goal::GoalStatus::Pending);
    let found = product_goals
        .iter()
        .any(|g| g.scope == "product" && g.title.contains("my-product"));
    assert!(
        found,
        "goal store must contain a 'product' scope goal after ProductCreate"
    );
}

#[test]
fn milestone_add_creates_goal() {
    let (store, handle) = make_handle();

    let resp = handle_daemon_request(
        &handle,
        DaemonRequest::MilestoneAdd {
            goal_id: "g-1".to_owned(),
            title: "Release v2".to_owned(),
            due_date: None,
        },
    );

    assert!(
        matches!(resp, DaemonResponse::Ok { .. }),
        "MilestoneAdd must return Ok, got {resp:?}"
    );
    let milestones = store.goals_by_status(urace_goals::goal::GoalStatus::Pending);
    let found = milestones
        .iter()
        .any(|g| g.scope == "milestone" && g.title == "Release v2");
    assert!(
        found,
        "goal store must contain a milestone goal after MilestoneAdd"
    );
}

#[test]
fn no_goal_store_returns_not_available() {
    let handle = RuntimeHandle::default();
    let resp = handle_daemon_request(&handle, DaemonRequest::InboxList);
    assert!(
        matches!(resp, DaemonResponse::NotAvailable { .. }),
        "must return NotAvailable when goal_store is None, got {resp:?}"
    );
}
