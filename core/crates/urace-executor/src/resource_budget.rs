//! A3 — Runtime budget enforcement for async executor dispatches.
//!
//! `RuntimeBudget` wraps any `Arc<dyn Executor>` and enforces wall-time
//! and memory caps per dispatch. Memory is enforced via cgroup v2 at the
//! process level (best-effort); wall-time is enforced via tokio timeout
//! (hard cutoff).
//!
//! # Invariants
//! - Authority decision is resolved once by the caller and passed through
//!   unchanged — budget enforcement does NOT re-request authority.
//! - A timed-out or memory-breached run returns `ExecutorResult::success = false`.
//!   The acceptance gate / mint path must check `result.success` before
//!   awarding `score_delta`. A breach never mints UCR.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};
use urace_authority::AuthorizationDecision;

/// Reason a budget was breached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BudgetBreach {
    WallTime,
    Memory,
}

impl std::fmt::Display for BudgetBreach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BudgetBreach::WallTime => write!(f, "wall-time cap exceeded"),
            BudgetBreach::Memory => write!(f, "memory cap exceeded"),
        }
    }
}

/// Per-dispatch runtime budget.
///
/// Defaults: 5-minute wall-time, 2 GiB memory — mirrors `ResourceBudgetParams::default()`.
#[derive(Debug, Clone)]
pub struct RuntimeBudget {
    pub wall_ms: u64,
    pub memory_mb: u64,
}

impl Default for RuntimeBudget {
    fn default() -> Self {
        RuntimeBudget {
            wall_ms: 300_000,
            memory_mb: 2048,
        }
    }
}

impl RuntimeBudget {
    /// Wrap `fut` with wall-time and memory caps.
    ///
    /// Memory limit is applied best-effort via cgroup v2 for the current
    /// process; wall-time is a hard tokio timeout.
    pub async fn guard<F, T>(&self, fut: F) -> Result<T, BudgetBreach>
    where
        F: Future<Output = T>,
    {
        let pid = std::process::id();
        let _ = crate::cgroup::apply_memory_limit_mb(pid, self.memory_mb);

        tokio::time::timeout(Duration::from_millis(self.wall_ms), fut)
            .await
            .map_err(|_| BudgetBreach::WallTime)
    }
}

/// Executor adapter that wraps an inner executor with a `RuntimeBudget`.
///
/// Usage:
/// ```ignore
/// let guarded = BudgetedExecutor::new(Arc::new(ClaudeAgentAdapter::from_env()), budget);
/// let result = guarded.execute(&spec, &decision).await;
/// ```
pub struct BudgetedExecutor {
    inner: Arc<dyn Executor>,
    budget: RuntimeBudget,
}

impl BudgetedExecutor {
    pub fn new(inner: Arc<dyn Executor>, budget: RuntimeBudget) -> Self {
        Self { inner, budget }
    }
}

impl Executor for BudgetedExecutor {
    fn class(&self) -> ExecutorClass {
        self.inner.class()
    }

    fn execute<'a>(
        &'a self,
        spec: &'a TaskSpec,
        decision: &'a AuthorizationDecision,
    ) -> BoxFuture<'a, ExecutorResult> {
        Box::pin(async move {
            let fut = self.inner.execute(spec, decision);
            match self.budget.guard(fut).await {
                Ok(result) => result,
                Err(breach) => ExecutorResult {
                    output: ExecutorOutput::Empty,
                    class: self.inner.class(),
                    success: false,
                    error_message: Some(format!("budget breach: {breach}")),
                },
            }
        })
    }

    fn default_timeout_ms(&self) -> u64 {
        self.budget.wall_ms
    }

    fn is_budgeted(&self) -> bool {
        true
    }
}

/// Wrap `inner` with a `BudgetedExecutor` using `RuntimeBudget::default()`.
///
/// Idempotent — if `inner.is_budgeted()` is already true, returns as-is
/// without wrapping again.
pub fn budgeted(inner: Arc<dyn Executor>, budget: RuntimeBudget) -> Arc<dyn Executor> {
    if inner.is_budgeted() {
        return inner;
    }
    Arc::new(BudgetedExecutor::new(inner, budget))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dummy;
    impl Executor for Dummy {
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
                    success: true,
                    error_message: None,
                }
            })
        }
    }

    #[tokio::test]
    async fn budgeted_is_idempotent() {
        let budget = RuntimeBudget::default();
        let once: Arc<dyn Executor> =
            Arc::new(BudgetedExecutor::new(Arc::new(Dummy), budget.clone()));
        // is_budgeted must be true for a BudgetedExecutor.
        assert!(once.is_budgeted());
        // Calling budgeted() again should return the same Arc (no double-wrap).
        let twice = budgeted(once.clone(), budget);
        // The returned executor is the same object — no second BudgetedExecutor layer.
        assert!(twice.is_budgeted());
        // Verify Arc pointer equality: budgeted() returned the original Arc unchanged.
        assert!(Arc::ptr_eq(&once, &twice));
    }

    struct InstantExecutor;
    impl Executor for InstantExecutor {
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
                    output: ExecutorOutput::Text("ok".into()),
                    class: ExecutorClass::AIAgent,
                    success: true,
                    error_message: None,
                }
            })
        }
    }

    struct SlowExecutor;
    impl Executor for SlowExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }
        fn execute<'a>(
            &'a self,
            _: &'a TaskSpec,
            _: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            Box::pin(async move {
                tokio::time::sleep(Duration::from_secs(60)).await;
                ExecutorResult {
                    output: ExecutorOutput::Text("done".into()),
                    class: ExecutorClass::AIAgent,
                    success: true,
                    error_message: None,
                }
            })
        }
    }

    fn dummy_spec() -> TaskSpec {
        TaskSpec::new("test-goal", "test")
    }

    #[tokio::test]
    async fn fast_executor_completes_under_budget() {
        let budget = RuntimeBudget {
            wall_ms: 5_000,
            memory_mb: 512,
        };
        let guarded = BudgetedExecutor::new(Arc::new(InstantExecutor), budget);
        let result = guarded
            .execute(&dummy_spec(), &AuthorizationDecision::Allow)
            .await;
        assert!(result.success);
    }

    #[tokio::test]
    async fn slow_executor_hits_wall_time() {
        let budget = RuntimeBudget {
            wall_ms: 50,
            memory_mb: 512,
        };
        let guarded = BudgetedExecutor::new(Arc::new(SlowExecutor), budget);
        let result = guarded
            .execute(&dummy_spec(), &AuthorizationDecision::Allow)
            .await;
        assert!(!result.success);
        assert!(result
            .error_message
            .as_deref()
            .unwrap_or("")
            .contains("wall-time"));
    }

    #[tokio::test]
    async fn breach_does_not_set_success() {
        let budget = RuntimeBudget {
            wall_ms: 1,
            memory_mb: 512,
        };
        let guarded = BudgetedExecutor::new(Arc::new(SlowExecutor), budget);
        let result = guarded
            .execute(&dummy_spec(), &AuthorizationDecision::Allow)
            .await;
        // success must be false — mint gate checks success before awarding score_delta
        assert!(
            !result.success,
            "breach must not produce a successful result"
        );
    }
}
