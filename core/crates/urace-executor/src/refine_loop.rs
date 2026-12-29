//! A1 — Iterative refine loop bounded by acceptance gate.
//!
//! Converts single-shot executor dispatch into a run → self-critique → revise
//! loop. The loop terminates when the acceptance gate passes or the budget
//! (iteration count, wall-time, token count) is exhausted.
//!
//! # Invariants
//! - Authority decision resolved once by the caller and threaded unchanged
//!   through every iteration — adapters never re-request authority (TOCTOU
//!   prevention, audit C3).
//! - `score_delta > 0` is only awarded on a gate-passing result.
//!   The caller must check `ExecutorResult::success` before minting.
//! - Budget exhaustion returns the last produced result with `success = false`
//!   rather than panicking.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use crate::ensemble::AdversarialResult;
use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{Executor, ExecutorOutput, ExecutorResult};
use tracing;
use urace_authority::AuthorizationDecision;

// ── AcceptanceGate trait ──────────────────────────────────────────────────────

/// Outcome of a single acceptance gate evaluation.
#[derive(Debug, Clone)]
pub enum GateOutcome {
    /// Result passes the gate; loop should return it.
    Pass,
    /// Result fails the gate with a reason string and numeric score.
    Fail { reason: String, score: f64 },
}

/// Thin trait over acceptance scoring, so the refine loop does not depend on
/// `urace-ledger` directly. Wire in a real implementation at the callsite.
pub trait AcceptanceGate: Send + Sync {
    fn evaluate<'a>(
        &'a self,
        result: &'a ExecutorResult,
    ) -> Pin<Box<dyn Future<Output = GateOutcome> + Send + 'a>>;
}

/// A permissive gate that always passes (useful for tests and solo warmup).
pub struct AlwaysPassGate;

impl AcceptanceGate for AlwaysPassGate {
    fn evaluate<'a>(
        &'a self,
        _result: &'a ExecutorResult,
    ) -> Pin<Box<dyn Future<Output = GateOutcome> + Send + 'a>> {
        Box::pin(async move { GateOutcome::Pass })
    }
}

/// A gate that always fails with a fixed reason (useful for budget-exhaustion tests).
pub struct AlwaysFailGate {
    pub reason: String,
}

impl AcceptanceGate for AlwaysFailGate {
    fn evaluate<'a>(
        &'a self,
        _result: &'a ExecutorResult,
    ) -> Pin<Box<dyn Future<Output = GateOutcome> + Send + 'a>> {
        let reason = self.reason.clone();
        Box::pin(async move { GateOutcome::Fail { reason, score: 0.0 } })
    }
}

// ── Budget ────────────────────────────────────────────────────────────────────

/// Resource limits for a single refine loop run.
#[derive(Debug, Clone)]
pub struct RefineBudget {
    /// Maximum number of executor calls (including the initial attempt).
    pub max_iterations: u32,
    /// Maximum wall-clock time for the entire loop in milliseconds.
    pub max_wall_ms: u64,
    /// Maximum total tokens consumed across all iterations.
    pub max_tokens: u64,
}

impl Default for RefineBudget {
    fn default() -> Self {
        RefineBudget {
            max_iterations: 3,
            max_wall_ms: 300_000,
            max_tokens: 50_000,
        }
    }
}

// ── RefineLoop ────────────────────────────────────────────────────────────────

/// Wraps a single executor and iterates until the gate passes or budget runs out.
pub struct RefineLoop {
    executor: Arc<dyn Executor>,
    gate: Arc<dyn AcceptanceGate>,
    budget: RefineBudget,
}

impl RefineLoop {
    /// Create a new `RefineLoop`.
    ///
    /// The executor SHOULD be wrapped with `resource_budget::budgeted()` before
    /// passing to enforce per-dispatch wall-time and memory caps (H6 invariant).
    pub fn new(
        executor: Arc<dyn Executor>,
        gate: Arc<dyn AcceptanceGate>,
        budget: RefineBudget,
    ) -> Self {
        Self {
            executor,
            gate,
            budget,
        }
    }

    /// Run the refine loop for `spec` under `decision`.
    ///
    /// Returns the first gate-passing `ExecutorResult`, or the last result
    /// produced before budget exhaustion (with `success = false`).
    pub async fn run(&self, spec: &TaskSpec, decision: &AuthorizationDecision) -> ExecutorResult {
        let start = Instant::now();
        let mut last: Option<ExecutorResult> = None;
        let mut tokens_used: u64 = 0;

        for _iter in 0..self.budget.max_iterations {
            if start.elapsed().as_millis() as u64 >= self.budget.max_wall_ms {
                break;
            }
            if tokens_used >= self.budget.max_tokens {
                break;
            }

            let spec_this_iter = match &last {
                None => spec.clone(),
                Some(prev) => {
                    if let GateOutcome::Fail { reason, score } = self.gate.evaluate(prev).await {
                        spec.with_prepended_critique(&format!(
                            "Prior attempt failed gate (score {score:.2}): {reason}. Revise."
                        ))
                    } else {
                        // Gate passed on the previous result — return it.
                        return last.unwrap();
                    }
                }
            };

            let result = self.executor.execute(&spec_this_iter, decision).await;

            if !result.success {
                return result;
            }

            // Approximate token accounting from output length.
            if let ExecutorOutput::Text(ref t) = result.output {
                tokens_used = tokens_used.saturating_add(estimate_tokens(t));
            }

            match self.gate.evaluate(&result).await {
                GateOutcome::Pass => return result,
                GateOutcome::Fail { .. } => {
                    last = Some(result);
                }
            }
        }

        // Budget exhausted: return a failure result.
        match last {
            Some(mut r) => {
                r.success = false;
                r.error_message = Some("refine loop budget exhausted".into());
                r
            }
            None => ExecutorResult {
                output: ExecutorOutput::Empty,
                class: self.executor.class(),
                success: false,
                error_message: Some("refine loop produced no output".into()),
            },
        }
    }

    /// Run the refine loop with an adversarial pair.
    ///
    /// For each iteration, `self.executor` acts as defender and `attacker` tries
    /// to refute the proposal. The loop exits when the gate passes on the
    /// defender's result and the attacker cannot produce a counter-example.
    ///
    /// The executor SHOULD be wrapped with `resource_budget::budgeted()` before
    /// passing (H6 invariant). The attacker should also be budgeted.
    pub async fn run_adversarial(
        &self,
        spec: &TaskSpec,
        decision: &AuthorizationDecision,
        attacker: Arc<dyn Executor>,
    ) -> ExecutorResult {
        let mut iterations = 0;
        let start = Instant::now();
        let mut last = ExecutorResult {
            output: ExecutorOutput::Empty,
            class: ExecutorClass::AIAgent,
            success: false,
            error_message: Some("no iterations completed".into()),
        };

        loop {
            if iterations >= self.budget.max_iterations {
                break;
            }
            if start.elapsed().as_millis() as u64 >= self.budget.max_wall_ms {
                break;
            }

            let adv = crate::ensemble::run_adversarial(
                Arc::clone(&self.executor),
                Arc::clone(&attacker),
                spec,
                decision,
            )
            .await;

            let (candidate, attacker_won) = match adv {
                AdversarialResult::DefenderWins(r) => (r, false),
                AdversarialResult::AttackerWins(r) => (r, true),
            };

            last = candidate.clone();

            if !attacker_won {
                let gate_outcome = self.gate.evaluate(&candidate).await;
                match gate_outcome {
                    GateOutcome::Pass => {
                        last = ExecutorResult {
                            success: true,
                            ..candidate
                        };
                        break;
                    }
                    GateOutcome::Fail { reason, .. } => {
                        tracing::debug!(
                            iteration = iterations,
                            reason = %reason,
                            "gate fail in adversarial loop"
                        );
                    }
                }
            }

            iterations += 1;
        }
        last
    }
}

/// Rough token count from text length (4 chars ≈ 1 token).
fn estimate_tokens(text: &str) -> u64 {
    (text.len() as u64).saturating_add(3) / 4
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor_class::{ExecutorClass, TaskSpec};
    use crate::executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};
    use std::sync::atomic::{AtomicU32, Ordering};
    use urace_authority::AuthorizationDecision;

    struct CountingExecutor {
        calls: Arc<AtomicU32>,
    }
    impl Executor for CountingExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }
        fn execute<'a>(
            &'a self,
            _: &'a TaskSpec,
            _: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            let calls = Arc::clone(&self.calls);
            Box::pin(async move {
                calls.fetch_add(1, Ordering::SeqCst);
                ExecutorResult {
                    output: ExecutorOutput::Text("output".into()),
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
                    error_message: Some("executor failed".into()),
                }
            })
        }
    }

    fn spec() -> TaskSpec {
        TaskSpec::new("g", "cap")
    }
    fn decision() -> AuthorizationDecision {
        AuthorizationDecision::Allow
    }

    #[tokio::test]
    async fn pass_on_first_iter() {
        let calls = Arc::new(AtomicU32::new(0));
        let exec = Arc::new(CountingExecutor {
            calls: Arc::clone(&calls),
        });
        let gate = Arc::new(AlwaysPassGate);
        let lp = RefineLoop::new(exec, gate, RefineBudget::default());
        let result = lp.run(&spec(), &decision()).await;
        assert!(result.success);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "should call executor exactly once"
        );
    }

    #[tokio::test]
    async fn budget_exhaustion_returns_failure() {
        let calls = Arc::new(AtomicU32::new(0));
        let exec = Arc::new(CountingExecutor {
            calls: Arc::clone(&calls),
        });
        let gate = Arc::new(AlwaysFailGate {
            reason: "bad output".into(),
        });
        let budget = RefineBudget {
            max_iterations: 3,
            max_wall_ms: 60_000,
            max_tokens: 100_000,
        };
        let lp = RefineLoop::new(exec, gate, budget);
        let result = lp.run(&spec(), &decision()).await;
        assert!(!result.success);
        // Should have made max_iterations calls.
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn executor_failure_returns_immediately() {
        let exec = Arc::new(FailExecutor);
        let gate = Arc::new(AlwaysPassGate);
        let lp = RefineLoop::new(exec, gate, RefineBudget::default());
        let result = lp.run(&spec(), &decision()).await;
        assert!(!result.success);
    }

    #[tokio::test]
    async fn wall_time_cap_stops_loop() {
        let calls = Arc::new(AtomicU32::new(0));
        let exec = Arc::new(CountingExecutor {
            calls: Arc::clone(&calls),
        });
        let gate = Arc::new(AlwaysFailGate {
            reason: "fail".into(),
        });
        // Tiny wall budget — loop exits after first iteration due to time check.
        let budget = RefineBudget {
            max_iterations: 100,
            max_wall_ms: 0,
            max_tokens: 999_999,
        };
        let lp = RefineLoop::new(exec, gate, budget);
        let result = lp.run(&spec(), &decision()).await;
        assert!(!result.success);
        // At most 1 call gets through before the wall-time check fires.
        assert!(calls.load(Ordering::SeqCst) <= 2);
    }
}
