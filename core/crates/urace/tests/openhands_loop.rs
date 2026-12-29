//! openhands_loop — integration tests that drive `OpenHandsAdapter` with the
//! in-process mock server.
//!
//! These tests mirror the structure of `e2e_execution_loop.rs` but focus on
//! the OpenHands adapter surface:
//!
//!   1. Happy path: mock server returns a completed result.
//!   2. Timeout: mock server never finishes; adapter must return Err.
//!   3. Config default: `OpenHandsConfig::default()` has the expected base_url.
//!   4. Governance isolation: execution does not grant authority over protected paths.
//!
//! All tests use `spawn_blocking` because `OpenHandsAdapter` uses a synchronous
//! reqwest client internally (matches the pattern in `e2e_execution_loop.rs`).
//!
//! Run with: `cargo test --test openhands_loop -- --nocapture`

use rust_decimal::Decimal;
use secrecy::SecretString;
use std::time::{SystemTime, UNIX_EPOCH};
use urace_authority::governance_guard::GovernanceGuard;
use urace_executor::mock_openhands_server::{MockOpenHandsServer, MockScenario};
use urace_executor::openhands_adapter::{OpenHandsAdapter, OpenHandsConfig};
use urace_types::{BoundedWorkRequestBuilder, ExecutorAdapter};

// ── Helpers ───────────────────────────────────────────────────────────────────

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Build a `BoundedWorkRequest` suitable for the mock server.
fn build_work_request(baseline: &str, timeout_secs: u64) -> urace_types::BoundedWorkRequest {
    BoundedWorkRequestBuilder::new(
        "intent-openhands-test",
        SecretString::new("test-token".to_string()),
        Decimal::new(100, 0),
        timeout_secs,
        baseline,
        "implement improvement: add hello fn",
    )
    .build()
    .expect("BoundedWorkRequestBuilder::build must succeed")
}

// ── Test 1: happy path ────────────────────────────────────────────────────────

/// Verify that `OpenHandsAdapter` completes a full submit/collect cycle against
/// the mock server and that the result carries the expected token count.
#[tokio::test]
async fn openhands_adapter_happy_path_via_mock() {
    let srv = MockOpenHandsServer::start(MockScenario {
        tokens_used: 50_000,
        never_finish: false,
        output: "--- diff output: +fn hello() {}".to_owned(),
    })
    .await;
    let base_url = srv.base_url().to_string();

    let result = tokio::task::spawn_blocking(move || {
        let cfg = OpenHandsConfig {
            base_url,
            api_key: None,
            poll_interval_ms: 10, // fast poll — no waits in tests
            max_polls: 50,
            request_timeout_secs: 120,
        };
        let adapter = OpenHandsAdapter::new(cfg);
        let request = build_work_request("abc123", 30);
        let handle = adapter.submit(request)?;
        adapter.collect(&handle)
    })
    .await
    .expect("spawn_blocking join")
    .expect("collect must succeed on happy path");

    assert_eq!(
        result.tokens_used, 50_000,
        "tokens_used must come from mock scenario"
    );
    assert!(
        result.actual_cost_usd > Decimal::ZERO,
        "actual_cost_usd must be positive"
    );
}

// ── Test 2: timeout returns error ─────────────────────────────────────────────

/// Verify that when the mock server never finishes, `OpenHandsAdapter::submit`
/// returns `Err` after exhausting its poll budget (timeout path).
#[tokio::test]
async fn openhands_adapter_timeout_returns_error() {
    let srv = MockOpenHandsServer::start(MockScenario::never_finish()).await;
    let base_url = srv.base_url().to_string();

    let err = tokio::task::spawn_blocking(move || {
        let cfg = OpenHandsConfig {
            base_url,
            api_key: None,
            poll_interval_ms: 10, // fast poll so we exhaust the timeout quickly
            max_polls: 2,         // only 2 polls — times out immediately
            request_timeout_secs: 120,
        };
        let adapter = OpenHandsAdapter::new(cfg);
        let request = build_work_request("abc123", 1); // 1-second wall timeout too
        adapter.submit(request)
    })
    .await
    .expect("spawn_blocking join");

    assert!(
        err.is_err(),
        "adapter must return Err when mock server never finishes; got Ok"
    );

    let e = err.unwrap_err();
    let msg = e.to_string().to_lowercase();
    assert!(
        msg.contains("timeout") || msg.contains("internal"),
        "error message must mention timeout or internal; got: {e}"
    );
}

// ── Test 3: OpenHandsConfig default has expected base_url ─────────────────────

/// Verify that `OpenHandsConfig::default()` is accessible and carries the
/// expected localhost base URL.  This is a structural/API-surface check.
#[test]
fn openhands_config_default_has_no_url() {
    let config = OpenHandsConfig::default();
    // The default base_url should point to the standard OpenHands port.
    assert_eq!(
        config.base_url, "http://localhost:3000",
        "OpenHandsConfig::default().base_url must be 'http://localhost:3000'"
    );
}

// ── Test 4: governance isolation ──────────────────────────────────────────────

/// Verify that after a successful `OpenHandsAdapter::execute` cycle, the
/// executor has NOT gained authority over protected governance paths.
///
/// `GovernanceGuard::check_path("intent", None, now, None)` must return `Err`
/// regardless of execution history — execution does not grant authority.
#[tokio::test]
async fn openhands_governance_isolation() {
    let srv = MockOpenHandsServer::start_default().await;
    let base_url = srv.base_url().to_string();

    // Run a successful execution cycle.
    tokio::task::spawn_blocking(move || {
        let cfg = OpenHandsConfig {
            base_url,
            api_key: None,
            poll_interval_ms: 10,
            max_polls: 50,
            request_timeout_secs: 120,
        };
        let adapter = OpenHandsAdapter::new(cfg);
        let request = build_work_request("abc123", 30);
        let handle = adapter.submit(request)?;
        adapter.collect(&handle)
    })
    .await
    .expect("spawn_blocking join")
    .expect("collect must succeed for governance isolation test");

    // After execution, the executor must NOT have authority over "intent".
    let check = GovernanceGuard::check_path("intent", None, now_secs(), None);
    assert!(
        check.is_err(),
        "execution must not grant authority over protected path 'intent'; got Ok"
    );
}
