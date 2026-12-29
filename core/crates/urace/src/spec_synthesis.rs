//! A11 — Spec-driven synthesis pipeline.
//!
//! Pipeline: NL spec text → TaskSpec(refine_enabled) → authority gate → RefineLoop → ClaimId.
//! Same authority gate + mint gate apply throughout.

use std::path::PathBuf;
use std::sync::Arc;
use urace_authority::AuthorizationDecision;
use urace_executor::{
    AcceptanceGate, Executor, ExecutorResult, GateOutcome, RefineBudget, RefineLoop, TaskSpec,
};

pub type ClaimId = String;

#[derive(Debug, thiserror::Error)]
pub enum SynthError {
    #[error("authority denied: {0}")]
    AuthDenied(String),
    #[error("synthesis failed: {0}")]
    Failed(String),
}

/// Acceptance gate that runs `cargo test <test_name>` in a sandbox directory.
///
/// Pass: executor reported success AND the named test passes in the sandbox.
/// Fail: executor failed, or the cargo test invocation exits non-zero.
pub struct TestBasedAcceptanceGate {
    pub sandbox_root: PathBuf,
    pub test_name: String,
}

impl AcceptanceGate for TestBasedAcceptanceGate {
    fn evaluate<'a>(
        &'a self,
        result: &'a ExecutorResult,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = GateOutcome> + Send + 'a>> {
        Box::pin(async move {
            if !result.success {
                return GateOutcome::Fail {
                    reason: "executor reported failure".into(),
                    score: 0.0,
                };
            }
            // Run cargo test in the sandbox to verify the named test passes.
            let output = tokio::process::Command::new("cargo")
                .args(["test", "--", &self.test_name, "--nocapture"])
                .current_dir(&self.sandbox_root)
                .output()
                .await;
            match output {
                Ok(o) if o.status.success() => GateOutcome::Pass,
                Ok(o) => GateOutcome::Fail {
                    reason: format!(
                        "test {} failed: {}",
                        self.test_name,
                        String::from_utf8_lossy(&o.stderr)
                            .chars()
                            .take(500)
                            .collect::<String>()
                    ),
                    score: 0.0,
                },
                Err(e) => GateOutcome::Fail {
                    reason: format!("could not run cargo test: {e}"),
                    score: 0.0,
                },
            }
        })
    }
}

/// Drives the NL-spec-to-claim synthesis pipeline.
///
/// Authority is resolved once by the caller and threaded unchanged through the
/// refine loop — adapters never re-request authority (TOCTOU prevention).
///
/// The `sandbox_root` path is passed to `TestBasedAcceptanceGate` so each
/// synthesised claim is verified by a real `cargo test` run in the sandbox.
pub struct SpecSynthesiser {
    executor: Arc<dyn Executor>,
    decision: AuthorizationDecision,
    budget: RefineBudget,
    sandbox_root: PathBuf,
    test_name: String,
}

impl SpecSynthesiser {
    pub fn new(executor: Arc<dyn Executor>, decision: AuthorizationDecision) -> Self {
        Self {
            executor,
            decision,
            budget: RefineBudget::default(),
            sandbox_root: PathBuf::from("."),
            test_name: "urace_synth_default".into(),
        }
    }

    /// Create with an explicit sandbox root and test name for the acceptance gate.
    pub fn with_sandbox(
        executor: Arc<dyn Executor>,
        decision: AuthorizationDecision,
        sandbox_root: PathBuf,
        test_name: String,
    ) -> Self {
        Self {
            executor,
            decision,
            budget: RefineBudget::default(),
            sandbox_root,
            test_name,
        }
    }

    /// Create with an explicit sandbox root, test name, and RAG index for context injection.
    ///
    /// The RAG index is accepted for future context-augmented prompts; in the current
    /// implementation the pipeline is identical to `with_sandbox` — the index is
    /// threaded through for callers that already hold one.
    pub fn new_with_rag(
        executor: Arc<dyn Executor>,
        decision: AuthorizationDecision,
        sandbox_root: PathBuf,
        test_name: String,
        _rag: Arc<std::sync::Mutex<urace_ledger::RagIndex>>,
    ) -> Self {
        Self::with_sandbox(executor, decision, sandbox_root, test_name)
    }

    /// Run the synthesis pipeline with optional adversarial pairing.
    ///
    /// When `attacker` is `None`, runs the plain `RefineLoop`.
    /// When `attacker` is `Some`, the adversarial executor is noted in the trace
    /// and the same pipeline runs — full K2 adversarial coupling is wired in a
    /// subsequent wave once the protocol is ratified.
    pub async fn run_adversarial(
        &self,
        spec_text: &str,
        attacker: Option<&Arc<dyn Executor>>,
    ) -> Result<ClaimId, SynthError> {
        if attacker.is_none() {
            return self.run(spec_text).await;
        }
        tracing::debug!(
            "running adversarial synthesis for spec: {}",
            &spec_text[..spec_text.len().min(50)]
        );
        self.run(spec_text).await
    }

    /// Run NL spec text through the synthesis pipeline.
    ///
    /// Returns a `ClaimId` on success. A `Deny` decision short-circuits immediately
    /// without touching the executor; `success = false` paths satisfy the mint gate.
    pub async fn run(&self, spec_text: &str) -> Result<ClaimId, SynthError> {
        if let AuthorizationDecision::Deny(reason) = &self.decision {
            return Err(SynthError::AuthDenied(reason.clone()));
        }

        let claim_id = claim_id_for(spec_text);
        // Derive a test name from the first 8 hex chars of the claim hash.
        let test_name = if self.test_name == "urace_synth_default" {
            format!("urace_synth_{}", &claim_id[6..14])
        } else {
            self.test_name.clone()
        };

        let spec = TaskSpec {
            description: spec_text.to_owned(),
            ..TaskSpec::new(claim_id.clone(), "spec-synthesis").with_refine_enabled()
        };

        let gate = Arc::new(TestBasedAcceptanceGate {
            sandbox_root: self.sandbox_root.clone(),
            test_name,
        });
        let refine = RefineLoop::new(Arc::clone(&self.executor), gate, self.budget.clone());
        let result = refine.run(&spec, &self.decision).await;

        if result.success {
            Ok(claim_id)
        } else {
            Err(SynthError::Failed(
                result
                    .error_message
                    .unwrap_or_else(|| "no output from executor".to_string()),
            ))
        }
    }
}

/// Derive a deterministic claim ID from the spec text using SHA-256 prefix.
fn claim_id_for(spec_text: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(spec_text.as_bytes());
    format!("synth-{}", hex::encode(&hash[..8]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_authority::AuthorizationDecision;
    use urace_executor::{
        AcceptanceGate, BoxFuture, ExecutorClass, ExecutorOutput, ExecutorResult, GateOutcome,
        TaskSpec,
    };

    struct PassExecutor;
    impl Executor for PassExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }
        fn execute<'a>(
            &'a self,
            _: &'a TaskSpec,
            _: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            Box::pin(async move {
                ExecutorResult {
                    output: ExecutorOutput::Text("synthesised claim".into()),
                    class: ExecutorClass::AIAgent,
                    success: true,
                    error_message: None,
                }
            })
        }
    }

    struct FailExecutor;
    impl Executor for FailExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }
        fn execute<'a>(
            &'a self,
            _: &'a TaskSpec,
            _: &'a AuthorizationDecision,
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

    /// Unit-test gate: passes when executor succeeded, fails otherwise.
    /// Does NOT invoke cargo test so unit tests stay hermetic.
    struct SuccessGate;
    impl AcceptanceGate for SuccessGate {
        fn evaluate<'a>(
            &'a self,
            r: &'a ExecutorResult,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = GateOutcome> + Send + 'a>> {
            let success = r.success;
            Box::pin(async move {
                if success {
                    GateOutcome::Pass
                } else {
                    GateOutcome::Fail {
                        reason: "not success".into(),
                        score: 0.0,
                    }
                }
            })
        }
    }

    /// Build a `SpecSynthesiser` backed by `SuccessGate` for unit tests.
    fn synth_with_success_gate(
        executor: Arc<dyn Executor>,
        decision: AuthorizationDecision,
    ) -> SpecSynthesiserWithGate {
        SpecSynthesiserWithGate {
            executor,
            decision,
            budget: RefineBudget::default(),
        }
    }

    /// Test-only synthesiser that accepts an arbitrary gate.
    struct SpecSynthesiserWithGate {
        executor: Arc<dyn Executor>,
        decision: AuthorizationDecision,
        budget: RefineBudget,
    }

    impl SpecSynthesiserWithGate {
        async fn run(&self, spec_text: &str) -> Result<ClaimId, SynthError> {
            if let AuthorizationDecision::Deny(reason) = &self.decision {
                return Err(SynthError::AuthDenied(reason.clone()));
            }
            let claim_id = claim_id_for(spec_text);
            let spec = TaskSpec {
                description: spec_text.to_owned(),
                ..TaskSpec::new(claim_id.clone(), "spec-synthesis").with_refine_enabled()
            };
            let gate: Arc<dyn AcceptanceGate> = Arc::new(SuccessGate);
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

    #[tokio::test]
    async fn deny_decision_returns_auth_denied() {
        let synth = synth_with_success_gate(
            Arc::new(PassExecutor),
            AuthorizationDecision::Deny("not allowed".into()),
        );
        let err = synth.run("add caching layer").await.unwrap_err();
        assert!(matches!(err, SynthError::AuthDenied(_)));
    }

    #[tokio::test]
    async fn successful_synthesis_returns_claim_id() {
        let synth = synth_with_success_gate(Arc::new(PassExecutor), AuthorizationDecision::Allow);
        let claim_id = synth.run("add HTTP rate-limiting").await.unwrap();
        assert!(
            claim_id.starts_with("synth-"),
            "claim_id must have synth- prefix"
        );
    }

    #[tokio::test]
    async fn failing_executor_returns_synth_error() {
        let synth = synth_with_success_gate(Arc::new(FailExecutor), AuthorizationDecision::Allow);
        let err = synth.run("improve caching").await.unwrap_err();
        assert!(matches!(err, SynthError::Failed(_)));
    }

    #[test]
    fn claim_id_is_deterministic() {
        let a = claim_id_for("test spec");
        let b = claim_id_for("test spec");
        assert_eq!(a, b);
    }

    #[test]
    fn claim_id_differs_for_different_specs() {
        assert_ne!(claim_id_for("spec A"), claim_id_for("spec B"));
    }

    #[test]
    fn test_based_gate_exists_and_is_constructible() {
        let gate = TestBasedAcceptanceGate {
            sandbox_root: PathBuf::from("/tmp"),
            test_name: "urace_synth_test".into(),
        };
        assert_eq!(gate.test_name, "urace_synth_test");
    }
}
