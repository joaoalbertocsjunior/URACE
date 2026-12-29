//! Sprint 52 — webhook → executor end-to-end test.
//!
//! Verifies the full path:
//!   POST /webhooks/github  →  goal created in GoalStore
//!   POST /mcp/tools/call execute_task  →  executor pool submits task  →  result returned

use axum::http::{Method, StatusCode};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc};
use tower::ServiceExt as _;
use urace_mcp::{McpServer, McpServerConfig, RuntimeHandle};

// ── Helpers ───────────────────────────────────────────────────────────────────

async fn send_json(
    app: axum::Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    extra_headers: Vec<(&'static str, &'static str)>,
) -> axum::response::Response {
    let mut req = axum::http::Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    for (k, v) in extra_headers {
        req = req.header(k, v);
    }
    let body_bytes = body
        .map(|v| axum::body::Body::from(serde_json::to_vec(&v).unwrap()))
        .unwrap_or_else(axum::body::Body::empty);
    let request = req.body(body_bytes).unwrap();
    app.oneshot(request).await.unwrap()
}

fn make_server_with_executor() -> McpServer {
    let goal_store = Arc::new(urace_goals::GoalStore::in_memory());

    let executor_pool = Arc::new(std::sync::Mutex::new(urace_executor::ExecutorPool::new(
        HashMap::new(),
        vec!["allow_all".into()],
    )));

    // Authority config: Full autonomy so execute_task is auto-authorized.
    let mut authority_config = HashMap::new();
    authority_config.insert("autonomy".into(), serde_json::Value::String("full".into()));
    authority_config.insert(
        "delegated".into(),
        json!([
            "local implementation changes",
            "objectives",
            "measurement",
            "assessment"
        ]),
    );

    McpServer::new(McpServerConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        authority_config,
        runtime: RuntimeHandle {
            goal_store: Some(Arc::clone(&goal_store)),
            executor_pool: Some(Arc::clone(&executor_pool)),
            ..RuntimeHandle::default()
        },
        goal_store: Some(goal_store),
        ..Default::default()
    })
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn webhook_push_creates_goal() {
    let server = make_server_with_executor();
    let gs = Arc::clone(server.config.runtime.goal_store.as_ref().unwrap());
    let router = server.router();

    let payload = json!({
        "ref": "refs/heads/main",
        "after": "abc123",
        "commits": [
            {
                "id": "abc123",
                "message": "fix: resolve memory leak in scheduler"
            }
        ],
        "repository": {
            "full_name": "acme/urace"
        },
        "pusher": {
            "name": "developer"
        }
    });

    let resp = send_json(
        router,
        Method::POST,
        "/webhooks/github",
        Some(payload),
        vec![("x-github-event", "push")],
    )
    .await;

    assert_eq!(resp.status(), StatusCode::OK);

    // Goal must have been created in the store (check active + in-progress).
    let active = gs.active_goals();
    let in_progress = gs.list_in_progress();
    assert!(
        !active.is_empty() || !in_progress.is_empty(),
        "webhook must create at least one goal"
    );
}

#[tokio::test]
async fn execute_task_submits_to_executor_pool() {
    let server = make_server_with_executor();
    let router = server.router();

    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "execute_task",
            "arguments": {
                "goal_id": "test-goal-42",
                "payload": "echo hello"
            }
        }
    });

    let resp = send_json(
        router,
        Method::POST,
        "/mcp/tools/call",
        Some(request),
        vec![],
    )
    .await;

    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&body_bytes).unwrap();

    // Result must carry the goal_id and a status field.
    let result = &body["result"];
    assert_eq!(
        result["goal_id"].as_str(),
        Some("test-goal-42"),
        "goal_id must be echoed in result"
    );
    assert!(
        result["status"].as_str().is_some(),
        "result must have a status field"
    );
    // Must not be an error response (which would have an "error" key at top level).
    assert!(
        body.get("error").is_none(),
        "unexpected JSON-RPC error: {body}"
    );
}

#[tokio::test]
async fn execute_task_denied_without_executor_pool() {
    let goal_store = Arc::new(urace_goals::GoalStore::in_memory());

    let mut authority_config = HashMap::new();
    authority_config.insert("autonomy".into(), json!("full"));
    authority_config.insert("delegated".into(), json!(["local implementation changes"]));

    // No executor_pool wired.
    let server = McpServer::new(McpServerConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        authority_config,
        runtime: RuntimeHandle {
            goal_store: Some(Arc::clone(&goal_store)),
            executor_pool: None,
            ..RuntimeHandle::default()
        },
        goal_store: Some(goal_store),
        ..Default::default()
    });
    let router = server.router();

    let request = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "execute_task",
            "arguments": { "goal_id": "g1", "payload": "echo x" }
        }
    });

    let resp = send_json(
        router,
        Method::POST,
        "/mcp/tools/call",
        Some(request),
        vec![],
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&body_bytes).unwrap();
    // Result should contain an error field (pool not wired).
    let result = &body["result"];
    assert!(
        result["error"].as_str().is_some(),
        "must return error when executor pool is not wired; got {body}"
    );
}
