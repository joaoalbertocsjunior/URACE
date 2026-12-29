/// Sprint 62 — CI goal lifecycle integration test.
///
/// Starts a minimal axum stub for POST /v1/messages, runs the planner against it,
/// and verifies that a plan is returned without hitting the real Anthropic API.
///
/// Run with: cargo test -p urace-work --features ci_integration_test -- goal_lifecycle
#[cfg(feature = "ci_integration_test")]
mod goal_lifecycle {
    use axum::{routing::post, Router};
    use std::net::SocketAddr;
    use tokio::net::TcpListener;
    use urace_work::{ClaudeAutoPlanner, PlanningContext};

    /// Returns a minimal Anthropic-shaped response containing one task JSON array.
    async fn stub_messages() -> axum::response::Json<serde_json::Value> {
        axum::response::Json(serde_json::json!({
            "content": [{
                "text": r#"[{"id":"ci-t1","status":"ready","dependencies":[]}]"#
            }]
        }))
    }

    async fn start_stub_server() -> u16 {
        let app = Router::new().route("/v1/messages", post(stub_messages));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        port
    }

    #[tokio::test]
    async fn goal_lifecycle_plan_stub_returns_task() {
        let port = start_stub_server().await;
        // Give the server a moment to start.
        tokio::time::sleep(tokio::time::Duration::from_millis(20)).await;

        let base_url = format!("http://127.0.0.1:{port}");
        // replan_interval_secs = 0 so the interval check passes immediately.
        let planner = ClaudeAutoPlanner::with_base_url("test-key", 0, &base_url);

        let goals = serde_json::json!([{"id": "ci-goal-1", "title": "CI goal"}]);
        let metrics = serde_json::json!({});
        let ctx = PlanningContext::default();

        let result =
            tokio::task::spawn_blocking(move || planner.maybe_plan(&goals, &metrics, &ctx))
                .await
                .unwrap();

        let plan = result
            .expect("planner returned error")
            .expect("planner returned None");
        assert!(
            !plan.tasks.is_empty(),
            "stub server must produce at least one planned task"
        );
        assert_eq!(plan.tasks[0].id, "ci-t1");
    }
}
