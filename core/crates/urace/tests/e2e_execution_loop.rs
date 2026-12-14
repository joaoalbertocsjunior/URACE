//! e2e_execution_loop — end-to-end integration test for the URACE execution loop.
//!
//! Proves that URACE can govern a complete improvement cycle:
//!   BoundedWorkRequest dispatch → OpenHandsAdapter submit/collect →
//!   EvidenceRecord → ReconciliationEngine → AcceptedStateResolver advance.
//!
//! All tests use an in-process mock HTTP server; no live external services.
//!
//! Run with: `cargo test --test e2e_execution_loop -- --nocapture`

use rust_decimal::Decimal;
use secrecy::SecretString;
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};
use urace_executor::openhands_adapter::{OpenHandsAdapter, OpenHandsConfig};
use urace_executor::mock_openhands_server::{MockOpenHandsServer, MockScenario};
use urace_governance::reconciliation::{
    ReconciliationEngine, ReconciliationInput, ReconciliationStage, ReconciliationVerdict,
};
use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};
use urace_state::accepted_state::{AcceptedProductState, AcceptedStateResolver};
use urace_types::{BoundedWorkRequestBuilder, ExecutorAdapter};

// ── Helpers ───────────────────────────────────────────────────────────────────

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn fresh_accepted_state(baseline: &str) -> AcceptedProductState {
    AcceptedProductState {
        product_state_id: uuid::Uuid::now_v7().to_string(),
        baseline_commit_hash: baseline.to_string(),
        active_intent_revision: "rev-1".to_string(),
        accepted_contributions: Vec::new(),
        pending_candidates: Vec::new(),
        last_updated_secs: 0,
        seq: 0,
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Build a `ReconciliationInput` wired for the happy path.
fn build_reconciliation_input(
    work_id: &str,
    baseline: &str,
    evidence: Vec<EvidenceRecord>,
    actual_cost_usd: Decimal,
) -> ReconciliationInput {
    ReconciliationInput {
        work_id: work_id.to_string(),
        baseline_commit_hash: baseline.to_string(),
        authority_grant_id: "grant-1".to_string(),
        authority_grant_expires_secs: now_secs() + 3600,
        artifact_hash: sha256_hex(b"mock patch diff"),
        evidence_records: evidence,
        active_intent_revision: "rev-1".to_string(),
        claimed_intent_revision: "rev-1".to_string(),
        reserved_budget_usd: Decimal::new(100, 0), // $100
        actual_cost_usd,
        quality_score: 0.9,
    }
}

/// Build a `BoundedWorkRequest` suitable for the mock server (small timeout, fast poll).
fn build_work_request(baseline: &str, timeout_secs: u64) -> urace_types::BoundedWorkRequest {
    BoundedWorkRequestBuilder::new(
        "intent-e2e-test",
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

#[tokio::test]
async fn e2e_happy_path() {
    // 1. Start mock server with default scenario (50 tokens, finishes immediately).
    let srv = MockOpenHandsServer::start_default().await;
    let base_url = srv.base_url().to_string();

    // 2. Submit and collect — both in one spawn_blocking so the adapter instance
    //    is shared without crossing the async/blocking boundary twice.
    let result = tokio::task::spawn_blocking(move || {
        let cfg = OpenHandsConfig {
            base_url,
            api_key: None,
            poll_interval_ms: 10, // fast poll — no 2-second waits in tests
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
    .expect("collect must succeed");

    // 3. Assert adapter-level outcomes.
    assert_eq!(result.tokens_used, 50, "tokens_used must come from mock");
    assert!(result.actual_cost_usd > Decimal::ZERO, "actual_cost_usd must be positive");

    let work_id = result.request_id.0.clone();

    // 4. Build DeterministicTest evidence record.
    let payload = result.output.clone().unwrap_or_default();
    let evidence = EvidenceRecord::new(
        &work_id,
        SourceType::DeterministicTest,
        sha256_hex(payload.as_bytes()),
        now_secs(),
    );

    // 5. Reconcile.
    let engine = ReconciliationEngine::new(0.8);
    let state = fresh_accepted_state("abc123");
    let input = build_reconciliation_input(
        &work_id,
        "abc123",
        vec![evidence.clone()],
        result.actual_cost_usd,
    );
    let verdict = engine
        .reconcile(&input, &state, now_secs())
        .expect("reconcile must not error");
    assert!(
        matches!(verdict, ReconciliationVerdict::Accepted),
        "happy path must be Accepted; got {verdict:?}"
    );

    // 6. Advance accepted state.
    let resolver = AcceptedStateResolver::new(state);
    let candidate_id = resolver
        .register_candidate(work_id.clone(), vec![evidence.evidence_id.clone()])
        .expect("register must succeed");
    let snap = resolver
        .accept_candidate(&candidate_id, true, &[evidence], 0.9)
        .expect("accept must succeed");

    assert_eq!(snap.seq, 1, "seq must advance to 1 after first acceptance");
    assert_eq!(
        snap.accepted_contributions.len(),
        1,
        "one contribution expected"
    );
}

// ── Test 2: ExecutorClaim evidence rejected ───────────────────────────────────

#[tokio::test]
async fn e2e_self_cert_rejected() {
    let srv = MockOpenHandsServer::start_default().await;
    let base_url = srv.base_url().to_string();

    let result = tokio::task::spawn_blocking(move || {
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
    .expect("join")
    .expect("collect");

    let work_id = result.request_id.0.clone();

    // Build an ExecutorClaim evidence record (self-cert).
    let payload = result.output.clone().unwrap_or_default();
    let evidence = EvidenceRecord::new(
        &work_id,
        SourceType::ExecutorClaim,
        sha256_hex(payload.as_bytes()),
        now_secs(),
    );

    let engine = ReconciliationEngine::new(0.8);
    let state = fresh_accepted_state("abc123");
    let input = build_reconciliation_input(
        &work_id,
        "abc123",
        vec![evidence],
        result.actual_cost_usd,
    );
    let verdict = engine
        .reconcile(&input, &state, now_secs())
        .expect("reconcile must not error");

    assert!(
        matches!(
            verdict,
            ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Evidence,
                ..
            }
        ),
        "ExecutorClaim-only evidence must be Rejected at Evidence stage; got {verdict:?}"
    );
}

// ── Test 3: budget overrun rejected ──────────────────────────────────────────

#[tokio::test]
async fn e2e_budget_overrun_rejected() {
    // Configure mock server to return a large token count → high actual_cost_usd.
    let srv = MockOpenHandsServer::start(MockScenario::with_tokens(999_999)).await;
    let base_url = srv.base_url().to_string();

    let result = tokio::task::spawn_blocking(move || {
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
    .expect("join")
    .expect("collect");

    let work_id = result.request_id.0.clone();
    let actual_cost = result.actual_cost_usd;

    let payload = result.output.unwrap_or_default();
    let evidence = EvidenceRecord::new(
        &work_id,
        SourceType::DeterministicTest,
        sha256_hex(payload.as_bytes()),
        now_secs(),
    );

    let engine = ReconciliationEngine::new(0.8);
    let state = fresh_accepted_state("abc123");

    // Reserved budget is tiny ($1) but actual cost from 999_999 tokens is huge.
    let input = ReconciliationInput {
        work_id: work_id.clone(),
        baseline_commit_hash: "abc123".to_string(),
        authority_grant_id: "grant-1".to_string(),
        authority_grant_expires_secs: now_secs() + 3600,
        artifact_hash: sha256_hex(b"mock patch"),
        evidence_records: vec![evidence],
        active_intent_revision: "rev-1".to_string(),
        claimed_intent_revision: "rev-1".to_string(),
        reserved_budget_usd: Decimal::new(1, 0), // $1 ceiling
        actual_cost_usd: actual_cost,            // should be ~$999.999
        quality_score: 0.9,
    };

    let verdict = engine
        .reconcile(&input, &state, now_secs())
        .expect("reconcile must not error");

    assert!(
        matches!(
            verdict,
            ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Resource,
                ..
            }
        ),
        "budget overrun must be Rejected at Resource stage; got {verdict:?}"
    );
}

// ── Test 4: timeout rejected ──────────────────────────────────────────────────

#[tokio::test]
async fn e2e_timeout_rejected() {
    // Configure mock server to never return "stopped".
    let srv = MockOpenHandsServer::start(MockScenario::never_finish()).await;
    let base_url = srv.base_url().to_string();

    // Set a 1-second timeout; adapter should return an error rather than loop forever.
    let err = tokio::task::spawn_blocking(move || {
        let cfg = OpenHandsConfig {
            base_url,
            api_key: None,
            poll_interval_ms: 10, // fast poll so we exhaust timeout quickly
            max_polls: 200,       // many polls, but timeout_seconds=1 cuts it off
            request_timeout_secs: 120,
        };
        let adapter = OpenHandsAdapter::new(cfg);
        let request = build_work_request("abc123", 1); // 1-second timeout
        adapter.submit(request)
    })
    .await
    .expect("spawn_blocking join");

    assert!(
        err.is_err(),
        "adapter must return Err when timeout expires; got Ok"
    );

    // Verify it's the expected timeout/internal error (not a panic).
    let e = err.unwrap_err();
    let msg = e.to_string().to_lowercase();
    assert!(
        msg.contains("timeout") || msg.contains("internal"),
        "error message must mention timeout or internal; got: {e}"
    );
}
