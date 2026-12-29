//! In-process mock OpenHands HTTP server for integration tests.
//!
//! Starts an axum server on `127.0.0.1:0` (OS-assigned port) and exposes the
//! subset of the OpenHands REST API that `OpenHandsAdapter` actually calls:
//!
//!   POST /api/conversations          → `{"conversation_id": "mock-conv-{N}"}`
//!   POST /api/conversations/{id}/events → 200 OK (task send acknowledgement)
//!   GET  /api/conversations/{id}     → configurable status/metrics payload
//!
//! The server shuts down cleanly when `MockOpenHandsServer` is dropped.
//!
//! For sequential multi-scenario tests, use `start_sequential(Vec<MockScenario>)`.
//! Each new conversation creation advances to the next scenario; the conversation
//! id encodes the scenario index so polling always returns the right scenario.
//!
//! Compiled when `cfg(test)` or when the `test-utils` Cargo feature is enabled.
//! Never included in production release builds.

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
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
        Self {
            tokens_used: tokens,
            ..Default::default()
        }
    }

    pub fn never_finish() -> Self {
        Self {
            never_finish: true,
            ..Default::default()
        }
    }

    /// Scenario that produces quality ≈ 0.50 (empty output, no test lines, no diff).
    /// Scores below the default quality threshold of 0.6 — triggers requeue.
    pub fn low_quality() -> Self {
        Self {
            tokens_used: 50,
            never_finish: false,
            output: String::new(),
        }
    }

    /// Scenario that produces quality ≈ 1.0 (10-line diff + test pass output).
    /// Scores above the default quality threshold of 0.6 — triggers accept.
    pub fn high_quality() -> Self {
        Self {
            tokens_used: 50,
            never_finish: false,
            output: concat!(
                "test result: ok. 5 passed; 0 failed\n",
                "+fn improvement_a() { /* added */ }\n",
                "+fn improvement_b() { /* added */ }\n",
                "+fn improvement_c() { /* added */ }\n",
                "+fn improvement_d() { /* added */ }\n",
                "+fn improvement_e() { /* added */ }\n",
                "+fn improvement_f() { /* added */ }\n",
                "+fn improvement_g() { /* added */ }\n",
                "+fn improvement_h() { /* added */ }\n",
                "+fn improvement_i() { /* added */ }\n",
                "+fn improvement_j() { /* added */ }\n",
            )
            .to_owned(),
        }
    }
}

// ── Shared server state ───────────────────────────────────────────────────────

struct MockServerState {
    scenarios: Vec<MockScenario>,
    /// Shared with MockOpenHandsServer handle — incremented once per POST /api/conversations.
    call_count: Arc<AtomicUsize>,
}

impl MockServerState {
    fn scenario_for_conv(&self, conv_id: &str) -> &MockScenario {
        // conv_id is "mock-conv-{N}" where N is the scenario index assigned at creation.
        let idx: usize = conv_id
            .strip_prefix("mock-conv-")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
            .min(self.scenarios.len() - 1);
        &self.scenarios[idx]
    }
}

// ── Server handle ─────────────────────────────────────────────────────────────

/// Handle to the running mock server. Shuts down when dropped.
pub struct MockOpenHandsServer {
    base_url: String,
    _shutdown_tx: oneshot::Sender<()>,
    /// Shared atomic with the axum state — readable via `request_count()`.
    call_count: Arc<AtomicUsize>,
}

impl MockOpenHandsServer {
    /// Start the server for the given scenario. Returns immediately once the
    /// TCP listener is bound (the server task runs in the background).
    pub async fn start(scenario: MockScenario) -> Self {
        Self::start_sequential(vec![scenario]).await
    }

    /// Start with the default scenario (50 tokens, finishes immediately).
    pub async fn start_default() -> Self {
        Self::start(MockScenario::default()).await
    }

    /// Start with a list of sequential scenarios.
    ///
    /// Each new conversation creation (POST /api/conversations) advances to the
    /// next scenario. The conversation id encodes the scenario index so subsequent
    /// GET calls for that conversation always use the matching scenario.
    /// After all scenarios are exhausted the last scenario is reused.
    pub async fn start_sequential(scenarios: Vec<MockScenario>) -> Self {
        assert!(
            !scenarios.is_empty(),
            "start_sequential requires at least one scenario"
        );

        let call_count = Arc::new(AtomicUsize::new(0));
        let state = Arc::new(MockServerState {
            scenarios,
            call_count: Arc::clone(&call_count),
        });

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("mock server: bind failed");
        let addr: SocketAddr = listener.local_addr().expect("mock server: local_addr");
        let base_url = format!("http://127.0.0.1:{}", addr.port());

        let app = Router::new()
            .route("/api/conversations", post(handle_create_conversation))
            .route("/api/conversations/:id/events", post(handle_send_event))
            .route("/api/conversations/:id", get(handle_get_conversation))
            .with_state(state);

        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                })
                .await
                .ok();
        });

        Self {
            base_url,
            _shutdown_tx: shutdown_tx,
            call_count,
        }
    }

    /// Returns the base URL, e.g. `"http://127.0.0.1:54321"`.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Number of conversation creation requests received (= executor invocations).
    pub fn request_count(&self) -> usize {
        self.call_count.load(Ordering::Relaxed)
    }
}

// ── Axum handlers ─────────────────────────────────────────────────────────────

async fn handle_create_conversation(State(state): State<Arc<MockServerState>>) -> Json<Value> {
    // Assign the current scenario index to this conversation, then advance.
    let idx = state.call_count.fetch_add(1, Ordering::SeqCst);
    Json(json!({ "conversation_id": format!("mock-conv-{idx}") }))
}

async fn handle_send_event(
    State(_state): State<Arc<MockServerState>>,
    Path(_conv_id): Path<String>,
) -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

async fn handle_get_conversation(
    State(state): State<Arc<MockServerState>>,
    Path(conv_id): Path<String>,
) -> Json<Value> {
    let scenario = state.scenario_for_conv(&conv_id);

    if scenario.never_finish {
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
        assert!(
            body["conversation_id"]
                .as_str()
                .unwrap_or("")
                .starts_with("mock-conv-"),
            "conversation_id must start with mock-conv-"
        );
    }

    #[tokio::test]
    async fn mock_server_status_returns_stopped() {
        let srv = MockOpenHandsServer::start_default().await;
        let client = reqwest::Client::new();
        // First create a conversation to get the right id.
        let create_resp: Value = client
            .post(format!("{}/api/conversations", srv.base_url()))
            .json(&json!({"initial_message": "hi", "repository": "base"}))
            .send()
            .await
            .expect("request failed")
            .json()
            .await
            .expect("json");
        let conv_id = create_resp["conversation_id"]
            .as_str()
            .unwrap_or("mock-conv-0");
        let resp = client
            .get(format!("{}/api/conversations/{conv_id}", srv.base_url()))
            .send()
            .await
            .expect("request failed");
        assert!(resp.status().is_success());
        let body: Value = resp.json().await.expect("json");
        assert_eq!(body["state"], "stopped");
        assert_eq!(body["metrics"]["model_stats"]["total_tokens"], 50);
    }

    #[tokio::test]
    async fn sequential_server_advances_scenarios() {
        let srv = MockOpenHandsServer::start_sequential(vec![
            MockScenario::low_quality(),
            MockScenario::high_quality(),
        ])
        .await;
        let client = reqwest::Client::new();

        // Conv 0 → low quality scenario (empty output).
        let r0: Value = client
            .post(format!("{}/api/conversations", srv.base_url()))
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let id0 = r0["conversation_id"].as_str().unwrap().to_string();
        let s0: Value = client
            .get(format!("{}/api/conversations/{id0}", srv.base_url()))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            s0["last_message"], "",
            "scenario 0 must return empty output"
        );

        // Conv 1 → high quality scenario (10-line diff).
        let r1: Value = client
            .post(format!("{}/api/conversations", srv.base_url()))
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let id1 = r1["conversation_id"].as_str().unwrap().to_string();
        let s1: Value = client
            .get(format!("{}/api/conversations/{id1}", srv.base_url()))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(
            s1["last_message"]
                .as_str()
                .unwrap_or("")
                .contains("+fn improvement_a"),
            "scenario 1 must return high-quality diff"
        );

        assert_eq!(srv.request_count(), 2);
    }
}
