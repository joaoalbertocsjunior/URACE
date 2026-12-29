//! 25-A — SoloExecutor: local-only executor for solo mode operation.
//!
//! When P2P networking is disabled (`solo_mode = true`), all work is dispatched
//! through SoloExecutor.  It delegates to a `ClaudeAgentAdapter` when one is
//! configured; otherwise it returns a local no-op success result so the
//! acceptance path can proceed without network calls.
//!
//! # Solo mode peg
//! When `solo_mode = true`, the peg rate is set to 1 (identity) for both rails.
//! No real Lightning or EVM settlement rail is required — UCR accounting works
//! without an external payment network.

use std::sync::atomic::{AtomicU64, Ordering};
use urace_settlement::payment_proof::PaymentProof;

#[cfg(feature = "noop-fallback")]
use crate::claude_agent_adapter::ClaudeAgentAdapter;
#[cfg(feature = "noop-fallback")]
use crate::executor_class::{ExecutorClass, TaskSpec};
#[cfg(feature = "noop-fallback")]
use crate::executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};
#[cfg(feature = "noop-fallback")]
use urace_authority::AuthorizationDecision;

/// Identity peg rate for solo mode — 1 UCR base unit = 1 sat = 1 stablecoin unit.
///
/// No real rail is required in solo mode; UCR accounting is purely internal.
pub const SOLO_PEG_RATE: u64 = 1;

/// Monotonically incrementing counter for solo-mode borrow proof nonces.
static SOLO_PROOF_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Generate a `PaymentProof::Solo` for a borrow in solo mode.
///
/// Uses an atomic counter as a nonce so each proof is unique within the process lifetime.
/// The proof is a bypass variant — it satisfies the PR-A gate without a real payment rail.
pub fn generate_solo_borrow_proof() -> PaymentProof {
    let nonce = SOLO_PROOF_COUNTER.fetch_add(1, Ordering::Relaxed);
    PaymentProof::Solo {
        nonce: format!("solo-{nonce}"),
    }
}

/// Solo-mode executor — dispatches work locally without P2P network calls.
///
/// Only compiled when the `noop-fallback` feature is enabled. This prevents
/// the no-op executor from being available in production builds where a real
/// adapter must be configured.
///
/// Construction:
/// - `SoloExecutor::new()` — no-op fallback (always succeeds, empty output).
/// - `SoloExecutor::with_claude(adapter)` — delegates to `ClaudeAgentAdapter`.
#[cfg(feature = "noop-fallback")]
pub struct SoloExecutor {
    inner: Option<ClaudeAgentAdapter>,
}

#[cfg(feature = "noop-fallback")]
impl SoloExecutor {
    /// Create a SoloExecutor with no inner adapter.
    /// All executions return a successful no-op result.
    pub fn new() -> Self {
        Self { inner: None }
    }

    /// Create a SoloExecutor backed by a `ClaudeAgentAdapter`.
    pub fn with_claude(adapter: ClaudeAgentAdapter) -> Self {
        Self {
            inner: Some(adapter),
        }
    }

    /// Generate a `PaymentProof::Solo` for a borrow in solo mode.
    pub fn generate_borrow_proof() -> PaymentProof {
        generate_solo_borrow_proof()
    }
}

#[cfg(feature = "noop-fallback")]
impl Default for SoloExecutor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "noop-fallback")]
impl Executor for SoloExecutor {
    fn class(&self) -> ExecutorClass {
        ExecutorClass::AIAgent
    }

    fn execute<'a>(
        &'a self,
        spec: &'a TaskSpec,
        decision: &'a AuthorizationDecision,
    ) -> BoxFuture<'a, ExecutorResult> {
        Box::pin(async move {
            match &self.inner {
                Some(adapter) => adapter.execute(spec, decision).await,
                None => ExecutorResult {
                    output: ExecutorOutput::Text(format!(
                        "solo-noop: completed task {}",
                        spec.capability_tag
                    )),
                    class: ExecutorClass::AIAgent,
                    success: true,
                    error_message: None,
                },
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "noop-fallback")]
    use urace_authority::AuthorizationDecision;

    /// Solo peg identity: SOLO_PEG_RATE is 1 so UCR accounting works without a real rail.
    #[test]
    fn solo_peg_rate_is_identity() {
        assert_eq!(
            SOLO_PEG_RATE, 1,
            "solo mode must use identity peg (no real rail needed)"
        );
    }

    #[test]
    fn generate_solo_borrow_proof_is_bypass() {
        let proof = generate_solo_borrow_proof();
        assert!(
            proof.is_bypass(),
            "solo borrow proof must be a bypass variant"
        );
        assert!(
            proof.proof_id().starts_with("solo:"),
            "proof_id must have solo: prefix"
        );
    }

    #[test]
    fn generate_solo_borrow_proof_nonces_are_unique() {
        let p1 = generate_solo_borrow_proof();
        let p2 = generate_solo_borrow_proof();
        assert_ne!(
            p1.proof_id(),
            p2.proof_id(),
            "consecutive solo proofs must have distinct nonces"
        );
    }

    #[cfg(feature = "noop-fallback")]
    mod noop_tests {
        use super::*;
        use crate::executor_class::TaskSpec;
        use crate::executor_trait::ExecutorOutput;

        /// 25-A: SoloExecutor accepts a work item and returns a result without network calls.
        #[tokio::test]
        async fn test_solo_executor_dispatches_work() {
            let executor = SoloExecutor::new();
            let spec = TaskSpec::new("goal-1", "compute_hash");
            let decision = AuthorizationDecision::Allow;
            let result = executor.execute(&spec, &decision).await;
            assert!(result.success, "SoloExecutor no-op must succeed");
            assert_eq!(result.class, ExecutorClass::AIAgent);
            match result.output {
                ExecutorOutput::Text(t) => assert!(t.contains("compute_hash")),
                other => panic!("expected Text output, got {:?}", other),
            }
        }

        /// SoloExecutor with ClaudeAgentAdapter falls back gracefully when no API key set.
        #[tokio::test]
        async fn test_solo_executor_with_claude_no_key() {
            use crate::claude_agent_adapter::ClaudeAgentAdapter;
            let adapter = ClaudeAgentAdapter::new(None);
            let executor = SoloExecutor::with_claude(adapter);
            let spec = TaskSpec::new("goal-2", "planning");
            let decision = AuthorizationDecision::Allow;
            let result = executor.execute(&spec, &decision).await;
            // No API key → ClaudeAgentAdapter returns failure (graceful degradation).
            assert!(!result.success);
            assert!(result
                .error_message
                .as_deref()
                .unwrap_or("")
                .contains("ANTHROPIC_API_KEY"));
        }

        #[test]
        fn generate_borrow_proof_is_bypass() {
            let proof = SoloExecutor::generate_borrow_proof();
            assert!(
                proof.is_bypass(),
                "solo borrow proof must be a bypass variant"
            );
            assert!(
                proof.proof_id().starts_with("solo:"),
                "proof_id must have solo: prefix"
            );
        }

        #[test]
        fn generate_borrow_proof_nonces_are_unique() {
            let p1 = SoloExecutor::generate_borrow_proof();
            let p2 = SoloExecutor::generate_borrow_proof();
            assert_ne!(
                p1.proof_id(),
                p2.proof_id(),
                "consecutive solo proofs must have distinct nonces"
            );
        }
    }
}
