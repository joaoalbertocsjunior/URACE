//! A2 — Ensemble dispatch: run N executors in parallel, return the best-scoring
//! passing result.
//!
//! # Invariants
//! - Authority decision is resolved once by the caller and shared across all
//!   parallel executors — adapters must not re-request authority (TOCTOU, audit C3).
//! - `score_delta > 0` is awarded only to the winning result at the callsite;
//!   losing outputs are discarded without triggering mint logic.
//! - If all executors fail, the first failure result is returned (not a panic).

use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{Executor, ExecutorOutput, ExecutorResult};
use std::sync::Arc;
use urace_authority::AuthorizationDecision;

/// Score an `ExecutorResult` for ensemble selection.
///
/// Higher is better. Successful results score based on output length as a
/// proxy for content richness; failures always score `f64::NEG_INFINITY`.
/// Replace with a real `AcceptanceRewardEngine` score at the callsite when
/// available.
pub fn score_result(result: &ExecutorResult) -> f64 {
    if !result.success {
        return f64::NEG_INFINITY;
    }
    match &result.output {
        ExecutorOutput::Text(t) => t.len() as f64,
        ExecutorOutput::Json(v) => v.to_string().len() as f64,
        ExecutorOutput::Empty => 0.0,
    }
}

/// Run up to `n` executors from `executors` in parallel against `spec` / `decision`,
/// then return the highest-scoring successful result.
///
/// If all executors fail the first failure is returned.
///
/// H6: each executor is wrapped with `budgeted()` before dispatch so wall-time
/// and memory caps are enforced per-member. Already-budgeted executors are not
/// double-wrapped (idempotent via `is_budgeted()`).
pub async fn route_ensemble(
    executors: &[Arc<dyn Executor>],
    spec: &TaskSpec,
    decision: &AuthorizationDecision,
    n: usize,
) -> ExecutorResult {
    let picks: Vec<Arc<dyn Executor>> = executors
        .iter()
        .take(n)
        .map(|e| {
            crate::resource_budget::budgeted(
                Arc::clone(e),
                crate::resource_budget::RuntimeBudget::default(),
            )
        })
        .collect();

    if picks.is_empty() {
        return ExecutorResult {
            output: ExecutorOutput::Empty,
            class: ExecutorClass::AIAgent,
            success: false,
            error_message: Some("ensemble: no executors registered".into()),
        };
    }

    let futs: Vec<_> = picks
        .iter()
        .map(|exec| {
            let exec = Arc::clone(exec);
            let spec = spec.clone();
            let decision = decision.clone();
            async move { exec.execute(&spec, &decision).await }
        })
        .collect();

    let results: Vec<ExecutorResult> = futures::future::join_all(futs).await;

    // Pick the highest-scoring passing result.
    let best = results.iter().filter(|r| r.success).max_by(|a, b| {
        score_result(a)
            .partial_cmp(&score_result(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    match best {
        Some(r) => r.clone(),
        None => results.into_iter().next().unwrap_or(ExecutorResult {
            output: ExecutorOutput::Empty,
            class: ExecutorClass::AIAgent,
            success: false,
            error_message: Some("ensemble: all executors failed".into()),
        }),
    }
}

/// Result of a single adversarial round between a defender and an attacker executor.
#[derive(Debug)]
pub enum AdversarialResult {
    /// Defender's proposal stood — attacker could not refute it.
    DefenderWins(ExecutorResult),
    /// Attacker produced a counter-example; defender's proposal is superseded.
    AttackerWins(ExecutorResult),
}

/// Runs an adversarial pair: `defender` proposes, `attacker` tries to refute.
///
/// Returns `DefenderWins` when the defender succeeded and the attacker failed,
/// or when both succeeded but the attacker's output contained no critique signal.
/// Returns `AttackerWins` when the attacker found a counter-example (output
/// contains "fail" or "counter") while the defender failed or the attacker
/// produced a stronger critique.
pub async fn run_adversarial(
    defender: Arc<dyn Executor>,
    attacker: Arc<dyn Executor>,
    spec: &TaskSpec,
    decision: &AuthorizationDecision,
) -> AdversarialResult {
    // Run both in parallel — authority decision resolved once by the caller (C3).
    let (def_result, att_result) = tokio::join!(
        defender.execute(spec, decision),
        attacker.execute(spec, decision),
    );
    // Defender succeeded, attacker failed — defender wins clearly.
    if def_result.success && !att_result.success {
        return AdversarialResult::DefenderWins(def_result);
    }
    // Attacker found a counter-example while defender failed.
    if !def_result.success && att_result.success {
        return AdversarialResult::AttackerWins(att_result);
    }
    // Both succeeded — attacker wins only if its output contains a critique signal.
    if att_result.success && def_result.success {
        let att_text = att_result.output.as_text().unwrap_or("");
        if att_text.to_lowercase().contains("fail") || att_text.to_lowercase().contains("counter") {
            return AdversarialResult::AttackerWins(att_result);
        }
    }
    AdversarialResult::DefenderWins(def_result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor_class::ExecutorClass;
    use crate::executor_trait::{BoxFuture, ExecutorOutput, ExecutorResult};
    use urace_authority::AuthorizationDecision;

    struct SuccessExecutor {
        label: String,
    }
    impl Executor for SuccessExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }
        fn execute<'a>(
            &'a self,
            _: &'a TaskSpec,
            _: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            let label = self.label.clone();
            Box::pin(async move {
                ExecutorResult {
                    output: ExecutorOutput::Text(label),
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
            ExecutorClass::LLMApi
        }
        fn execute<'a>(
            &'a self,
            _: &'a TaskSpec,
            _: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            Box::pin(async move {
                ExecutorResult {
                    output: ExecutorOutput::Empty,
                    class: ExecutorClass::LLMApi,
                    success: false,
                    error_message: Some("fail".into()),
                }
            })
        }
    }

    fn spec() -> TaskSpec {
        TaskSpec::new("g", "cap")
    }
    fn allow() -> AuthorizationDecision {
        AuthorizationDecision::Allow
    }

    #[tokio::test]
    async fn n1_returns_single_executor_result() {
        let execs: Vec<Arc<dyn Executor>> = vec![Arc::new(SuccessExecutor { label: "A".into() })];
        let result = route_ensemble(&execs, &spec(), &allow(), 1).await;
        assert!(result.success);
        assert_eq!(result.output, ExecutorOutput::Text("A".into()));
    }

    #[tokio::test]
    async fn n2_returns_longer_output() {
        let execs: Vec<Arc<dyn Executor>> = vec![
            Arc::new(SuccessExecutor {
                label: "short".into(),
            }),
            Arc::new(SuccessExecutor {
                label: "a much longer output string".into(),
            }),
        ];
        let result = route_ensemble(&execs, &spec(), &allow(), 2).await;
        assert!(result.success);
        // Longer output should win.
        assert_eq!(
            result.output,
            ExecutorOutput::Text("a much longer output string".into())
        );
    }

    #[tokio::test]
    async fn failing_executors_skipped_passing_wins() {
        let execs: Vec<Arc<dyn Executor>> = vec![
            Arc::new(FailExecutor),
            Arc::new(SuccessExecutor {
                label: "good".into(),
            }),
            Arc::new(FailExecutor),
        ];
        let result = route_ensemble(&execs, &spec(), &allow(), 3).await;
        assert!(result.success);
        assert_eq!(result.output, ExecutorOutput::Text("good".into()));
    }

    #[tokio::test]
    async fn all_fail_returns_failure() {
        let execs: Vec<Arc<dyn Executor>> = vec![Arc::new(FailExecutor), Arc::new(FailExecutor)];
        let result = route_ensemble(&execs, &spec(), &allow(), 2).await;
        assert!(!result.success);
    }

    #[tokio::test]
    async fn empty_executor_list_returns_failure() {
        let execs: Vec<Arc<dyn Executor>> = vec![];
        let result = route_ensemble(&execs, &spec(), &allow(), 3).await;
        assert!(!result.success);
    }
}

#[cfg(test)]
mod adversarial_tests {
    use super::*;
    use crate::executor_class::{ExecutorClass, TaskSpec};
    use crate::executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};
    use urace_authority::AuthorizationDecision;

    struct AlwaysSucceedExecutor;
    impl Executor for AlwaysSucceedExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }
        fn execute<'a>(
            &'a self,
            _: &'a TaskSpec,
            _: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            Box::pin(async {
                ExecutorResult {
                    output: ExecutorOutput::Text("ok".into()),
                    class: ExecutorClass::AIAgent,
                    success: true,
                    error_message: None,
                }
            })
        }
    }

    struct AlwaysFailExecutor;
    impl Executor for AlwaysFailExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }
        fn execute<'a>(
            &'a self,
            _: &'a TaskSpec,
            _: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            Box::pin(async {
                ExecutorResult {
                    output: ExecutorOutput::Empty,
                    class: ExecutorClass::AIAgent,
                    success: false,
                    error_message: Some("fail".into()),
                }
            })
        }
    }

    struct CritiqueExecutor;
    impl Executor for CritiqueExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }
        fn execute<'a>(
            &'a self,
            _: &'a TaskSpec,
            _: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            Box::pin(async {
                ExecutorResult {
                    output: ExecutorOutput::Text("FAIL: found counter-example in edge case".into()),
                    class: ExecutorClass::AIAgent,
                    success: true,
                    error_message: None,
                }
            })
        }
    }

    fn spec() -> TaskSpec {
        TaskSpec::new("t1", "test")
    }
    fn allow() -> AuthorizationDecision {
        AuthorizationDecision::Allow
    }

    #[tokio::test]
    async fn defender_wins_when_attacker_fails() {
        let r = run_adversarial(
            Arc::new(AlwaysSucceedExecutor),
            Arc::new(AlwaysFailExecutor),
            &spec(),
            &allow(),
        )
        .await;
        assert!(matches!(r, AdversarialResult::DefenderWins(_)));
    }

    #[tokio::test]
    async fn attacker_wins_when_defender_fails() {
        let r = run_adversarial(
            Arc::new(AlwaysFailExecutor),
            Arc::new(AlwaysSucceedExecutor),
            &spec(),
            &allow(),
        )
        .await;
        assert!(matches!(r, AdversarialResult::AttackerWins(_)));
    }

    #[tokio::test]
    async fn attacker_wins_on_critique_signal() {
        let r = run_adversarial(
            Arc::new(AlwaysSucceedExecutor),
            Arc::new(CritiqueExecutor),
            &spec(),
            &allow(),
        )
        .await;
        assert!(matches!(r, AdversarialResult::AttackerWins(_)));
    }

    #[tokio::test]
    async fn defender_wins_when_attacker_has_no_critique() {
        let r = run_adversarial(
            Arc::new(AlwaysSucceedExecutor),
            Arc::new(AlwaysSucceedExecutor),
            &spec(),
            &allow(),
        )
        .await;
        // Both succeed, neither has a critique signal — defender wins.
        assert!(matches!(r, AdversarialResult::DefenderWins(_)));
    }
}
