//! Sprint 187 — web UI live daemon connection tests.
//!
//! Verifies that /api/vitals reflects live RuntimeHandle state rather than
//! only the state file on disk.

use axum::Router;
use axum::{body::Body, http::Request};
use std::sync::Arc;
use tower::ServiceExt;
use urace_goals::goal::{current_unix_secs, Goal, GoalStatus};
use urace_goals::GoalStore;
use urace_mcp::server::RuntimeHandle;
use urace_web::{routes, AppState};

fn make_app_state(store: Arc<GoalStore>) -> AppState {
    let handle = RuntimeHandle {
        goal_store: Some(store),
        ..Default::default()
    };
    urace_web::make_test_state(Arc::new(handle))
}

fn build_router(state: AppState) -> Router {
    Router::new()
        .nest("/api/vitals", routes::vitals::router())
        .with_state(state)
}

#[tokio::test]
async fn web_vitals_reflects_live_state() {
    let store = Arc::new(GoalStore::in_memory());

    // Insert one live goal — this would not be in state files yet.
    store
        .create(Goal {
            goal_id: "live-g1".to_owned(),
            title: "live test goal".to_owned(),
            scope: "test".to_owned(),
            status: GoalStatus::Pending,
            created_at: "epoch-0".to_owned(),
            completed_at: None,
            score_delta: None,
            updated_at_secs: current_unix_secs(),
            pass_count: 0,
            priority: 0,
            ..Default::default()
        })
        .unwrap();

    let state = make_app_state(Arc::clone(&store));
    let app = build_router(state);

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/vitals")
                .header("Authorization", "Bearer test")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), 200, "vitals must return 200");

    let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

    // live_goal_count comes from the RuntimeHandle, not from state files.
    let live_goal_count = json
        .get("live_goal_count")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    assert!(
        live_goal_count >= 1,
        "live_goal_count must be >= 1 (got {live_goal_count})"
    );

    let live = json.get("live").and_then(|v| v.as_bool()).unwrap_or(false);
    assert!(
        live,
        "vitals must set live=true when RuntimeHandle is present"
    );
}
