//! E1 — End-to-end: tempdir sandbox → SpecSynthesiserWithGate.run → claim accepted →
//! RegressionSuite materialised → second synth sees the first test in regression set.
//!
//! Uses a mock executor and an in-process acceptance gate so no real LLM or
//! cargo test invocation is needed.

use std::sync::Arc;
use tempfile::TempDir;
use urace::spec_synthesis::{ClaimId, SynthError};
use urace_authority::AuthorizationDecision;
use urace_executor::{
    AcceptanceGate, BoxFuture, ExecutorClass, ExecutorOutput, ExecutorResult, GateOutcome,
    RefineBudget, RefineLoop, TaskSpec,
};
use urace_ledger::{Embedder, HashEmbedder, RagEntry, RagIndex, RegressionSuite};

// ── Mock executor ─────────────────────────────────────────────────────────────

struct PassExecutor;

impl urace_executor::Executor for PassExecutor {
    fn class(&self) -> ExecutorClass {
        ExecutorClass::AIAgent
    }

    fn execute<'a>(
        &'a self,
        _spec: &'a TaskSpec,
        _decision: &'a AuthorizationDecision,
    ) -> BoxFuture<'a, ExecutorResult> {
        Box::pin(async move {
            ExecutorResult {
                output: ExecutorOutput::Text("synthesised implementation".into()),
                class: ExecutorClass::AIAgent,
                success: true,
                error_message: None,
            }
        })
    }
}

struct FailExecutor;

impl urace_executor::Executor for FailExecutor {
    fn class(&self) -> ExecutorClass {
        ExecutorClass::AIAgent
    }

    fn execute<'a>(
        &'a self,
        _spec: &'a TaskSpec,
        _decision: &'a AuthorizationDecision,
    ) -> BoxFuture<'a, ExecutorResult> {
        Box::pin(async move {
            ExecutorResult {
                output: ExecutorOutput::Empty,
                class: ExecutorClass::AIAgent,
                success: false,
                error_message: Some("executor unavailable".into()),
            }
        })
    }
}

// ── In-process acceptance gate ────────────────────────────────────────────────

/// Passes when executor.success is true; never invokes cargo.
struct InProcessSuccessGate;

impl AcceptanceGate for InProcessSuccessGate {
    fn evaluate<'a>(
        &'a self,
        result: &'a ExecutorResult,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = GateOutcome> + Send + 'a>> {
        let success = result.success;
        Box::pin(async move {
            if success {
                GateOutcome::Pass
            } else {
                GateOutcome::Fail {
                    reason: "executor reported failure".into(),
                    score: 0.0,
                }
            }
        })
    }
}

// ── Test-local synthesiser that accepts an arbitrary gate ─────────────────────

struct SpecSynthesiserWithGate {
    executor: Arc<dyn urace_executor::Executor>,
    decision: AuthorizationDecision,
    budget: RefineBudget,
}

impl SpecSynthesiserWithGate {
    fn new(executor: Arc<dyn urace_executor::Executor>, decision: AuthorizationDecision) -> Self {
        Self {
            executor,
            decision,
            budget: RefineBudget::default(),
        }
    }

    async fn run(&self, spec_text: &str) -> Result<ClaimId, SynthError> {
        if let AuthorizationDecision::Deny(reason) = &self.decision {
            return Err(SynthError::AuthDenied(reason.clone()));
        }
        let claim_id = claim_id_for(spec_text);
        let spec = TaskSpec {
            description: spec_text.to_owned(),
            ..TaskSpec::new(claim_id.clone(), "spec-synthesis").with_refine_enabled()
        };
        let gate: Arc<dyn AcceptanceGate> = Arc::new(InProcessSuccessGate);
        let refine = RefineLoop::new(Arc::clone(&self.executor), gate, self.budget.clone());
        let result = refine.run(&spec, &self.decision).await;
        if result.success {
            Ok(claim_id)
        } else {
            Err(SynthError::Failed(
                result
                    .error_message
                    .unwrap_or_else(|| "no output from executor".into()),
            ))
        }
    }
}

fn claim_id_for(spec_text: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(spec_text.as_bytes());
    format!("synth-{}", hex::encode(&hash[..8]))
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn solo_loop_accepts_passing_implementation_and_curates_regression_suite() {
    let _dir = TempDir::new().unwrap();

    // Build the in-process synthesiser with the passing executor.
    let synth = SpecSynthesiserWithGate::new(Arc::new(PassExecutor), AuthorizationDecision::Allow);

    // First synthesis: "feature A".
    let claim_id_a = synth
        .run("feature A: HTTP rate-limiting")
        .await
        .expect("first synthesis must succeed");
    assert!(
        claim_id_a.starts_with("synth-"),
        "claim_id must carry synth- prefix; got: {claim_id_a}"
    );

    // Second synthesis: "feature B" — must produce a distinct claim ID.
    let claim_id_b = synth
        .run("feature B: response caching")
        .await
        .expect("second synthesis must succeed");
    assert!(
        claim_id_b.starts_with("synth-"),
        "second claim_id must carry synth- prefix; got: {claim_id_b}"
    );
    assert_ne!(
        claim_id_a, claim_id_b,
        "different specs must produce different claim IDs"
    );

    // Materialise a regression suite from both accepted claims.
    let emb = HashEmbedder;
    let mut rag = RagIndex::new();
    rag.rebuild(
        &emb,
        vec![
            (
                claim_id_a.clone(),
                "feature A: HTTP rate-limiting".into(),
                "write:src/".into(),
            ),
            (
                claim_id_b.clone(),
                "feature B: response caching".into(),
                "write:src/".into(),
            ),
        ]
        .into_iter(),
    );
    assert_eq!(rag.len(), 2, "RAG index must hold both accepted claims");

    // Insert test bodies and verify materialisation.
    let test_dir = TempDir::new().unwrap();
    let suite = RegressionSuite::new(test_dir.path().to_path_buf());

    let entries: Vec<RagEntry> = vec![
        RagEntry {
            claim_id: claim_id_a.clone(),
            embedding: emb.embed("feature A"),
            text: "feature A: HTTP rate-limiting".into(),
            authority_scope: "write:src/".into(),
            test_body: Some("#[test] fn test_rate_limit() { assert!(true); }".into()),
        },
        RagEntry {
            claim_id: claim_id_b.clone(),
            embedding: emb.embed("feature B"),
            text: "feature B: response caching".into(),
            authority_scope: "write:src/".into(),
            test_body: None, // no test body yet
        },
    ];

    let written = suite.materialise(&entries).unwrap();
    assert_eq!(
        written.len(),
        1,
        "only the entry with a test_body must be written"
    );
    assert!(
        written[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("urace_regression_"),
        "written file must have urace_regression_ prefix"
    );

    // A second synth can retrieve the first claim from the RAG index.
    let query = emb.embed("HTTP rate limiting");
    let hits = rag.top_k(&query, 1, &[]);
    assert_eq!(hits.len(), 1);
    assert_eq!(
        hits[0].0.claim_id, claim_id_a,
        "RAG must surface the rate-limiting claim first"
    );
}

#[tokio::test]
async fn solo_loop_rejects_when_target_test_stays_red() {
    let synth = SpecSynthesiserWithGate::new(Arc::new(FailExecutor), AuthorizationDecision::Allow);

    let err = synth.run("feature C: persistent queue").await.unwrap_err();

    assert!(
        matches!(err, SynthError::Failed(_)),
        "failing executor must surface as SynthError::Failed; got: {err:?}"
    );
}

#[tokio::test]
async fn solo_loop_deny_decision_short_circuits_before_executor() {
    let synth = SpecSynthesiserWithGate::new(
        Arc::new(PassExecutor),
        AuthorizationDecision::Deny("test policy denies synthesis".into()),
    );

    let err = synth.run("feature D: metrics dashboard").await.unwrap_err();
    assert!(
        matches!(err, SynthError::AuthDenied(_)),
        "Deny decision must surface as SynthError::AuthDenied; got: {err:?}"
    );
}

#[test]
fn claim_id_is_deterministic_and_has_synth_prefix() {
    let a = claim_id_for("add caching layer");
    let b = claim_id_for("add caching layer");
    assert_eq!(a, b, "claim_id_for must be deterministic");
    assert!(a.starts_with("synth-"), "claim_id must start with synth-");
}

#[test]
fn different_specs_produce_different_claim_ids() {
    let a = claim_id_for("spec alpha");
    let b = claim_id_for("spec beta");
    assert_ne!(a, b, "distinct specs must produce distinct claim IDs");
}

#[test]
fn rag_index_top_k_filters_by_authority_scope() {
    let emb = HashEmbedder;
    let mut idx = RagIndex::new();
    idx.rebuild(
        &emb,
        vec![
            (
                "c1".into(),
                "async executor feature".into(),
                "write:src/".into(),
            ),
            ("c2".into(), "tokio runtime feature".into(), "read:*".into()),
        ]
        .into_iter(),
    );

    let query = emb.embed("async executor");
    let hits = idx.top_k(&query, 2, &["write:src/"]);
    assert_eq!(hits.len(), 1, "scope filter must exclude read:* entry");
    assert_eq!(hits[0].0.claim_id, "c1");
}
