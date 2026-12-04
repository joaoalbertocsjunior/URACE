//! In-process mock OpenHands HTTP server for integration tests.
//!
//! Starts an axum server on `127.0.0.1:0` (OS-assigned port) and exposes the
//! subset of the OpenHands REST API that `OpenHandsAdapter` actually calls:
//!
//!   POST /api/conversations          → `{"conversation_id": "mock-conv-1"}`
//!   POST /api/conversations/{id}/events → 200 OK (task send acknowledgement)
//!   GET  /api/conversations/{id}     → configurable status/metrics payload
//!
//! The server shuts down cleanly when `MockOpenHandsServer` is dropped.
//!
//! Compiled when `cfg(test)` or when the `test-utils` Cargo feature is enabled.
//! Never included in production release builds.

use std::net::SocketAddr;
use std::sync::Arc;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::sync::oneshot;

/// Configuration for one mock scenario.
///
/// `tokens_used` controls the value returned in `/metrics/model_stats/total_tokens`.
/// `never_finish` makes the status endpoint always return `state: "running"` so the
/// adapter times out rather than completing.
#[derive(Debug, Clone)]
pub struct MockScenario {
    pub tokens_used: u64,
    pub never_finish: bool,
    pub output: String,
}

impl Default for MockScenario {
    fn default() -> Self {
        Self {
            tokens_used: 50,
            never_finish: false,
            output: "--- diff output: +fn hello() {}".to_owned(),
        }
    }
}

impl MockScenario {
    pub fn with_tokens(tokens: u64) -> Self {
        Self { tokens_used: tokens, ..Default::default() }
    }

    pub fn never_finish() -> Self {
        Self { never_finish: true, ..Default::default() }
    }
}

/// Handle to the running mock server. Shuts down when dropped.
pub struct MockOpenHandsServer {
    base_url: String,
    _shutdown_tx: oneshot::Sender<()>,
}

impl MockOpenHandsServer {
    /// Start the server for the given scenario. Returns immediately once the
    /// TCP listener is bound (the server task runs in the background).
    pub async fn start(scenario: MockScenario) -> Self {
        let scenario = Arc::new(scenario);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("mock server: bind failed");
        let addr: SocketAddr = listener.local_addr().expect("mock server: local_addr");
        let base_url = format!("http://127.0.0.1:{}", addr.port());

        let app = Router::new()
            .route("/api/conversations", post(handle_create_conversation))
            .route("/api/conversations/:id/events", post(handle_send_event))
            .route("/api/conversations/:id", get(handle_get_conversation))
            .with_state(scenario);

        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                })
                .await
                .ok();
        });

        Self { base_url, _shutdown_tx: shutdown_tx }
    }

    /// Start with the default scenario (50 tokens, finishes immediately).
    pub async fn start_default() -> Self {
        Self::start(MockScenario::default()).await
    }

    /// Returns the base URL, e.g. `"http://127.0.0.1:54321"`.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
}

// ── Axum handlers ─────────────────────────────────────────────────────────────

async fn handle_create_conversation(
    State(_scenario): State<Arc<MockScenario>>,
) -> Json<Value> {
    Json(json!({ "conversation_id": "mock-conv-1" }))
}

async fn handle_send_event(
    State(_scenario): State<Arc<MockScenario>>,
    Path(_conv_id): Path<String>,
) -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

async fn handle_get_conversation(
    State(scenario): State<Arc<MockScenario>>,
    Path(_conv_id): Path<String>,
) -> Json<Value> {
    if scenario.never_finish {
        // Always report "running" so the adapter eventually times out.
        return Json(json!({ "state": "running" }));
    }

    Json(json!({
        "state": "stopped",
        "last_message": scenario.output,
        "metrics": {
            "model_stats": {
                "total_tokens": scenario.tokens_used,
                "total_cost": (scenario.tokens_used as f64) * 0.001,
            }
        }
    }))
}

// ── Unit smoke-test ───────────────────────────────────────────────────────────

#[cfg(test)]
mod inner_tests {
    use super::*;

    #[tokio::test]
    async fn mock_server_responds_to_create() {
        let srv = MockOpenHandsServer::start_default().await;
        let client = reqwest::Client::new();
        let resp = client
            .post(format!("{}/api/conversations", srv.base_url()))
            .json(&json!({"initial_message": "hi", "repository": "base"}))
            .send()
            .await
            .expect("request failed");
        assert!(resp.status().is_success());
        let body: Value = resp.json().await.expect("json");
        assert_eq!(body["conversation_id"], "mock-conv-1");
    }

    #[tokio::test]
    async fn mock_server_status_returns_stopped() {
        let srv = MockOpenHandsServer::start_default().await;
        let client = reqwest::Client::new();
        let resp = client
            .get(format!("{}/api/conversations/mock-conv-1", srv.base_url()))
            .send()
            .await
            .expect("request failed");
        assert!(resp.status().is_success());
        let body: Value = resp.json().await.expect("json");
        assert_eq!(body["state"], "stopped");
        assert_eq!(body["metrics"]["model_stats"]["total_tokens"], 50);
    }
}
