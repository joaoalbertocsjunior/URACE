//! G213 — Agnostic `Executor` trait.
//!
//! All concrete executor adapters implement this trait so dispatch can hold
//! `Arc<dyn Executor>` without knowing the concrete type.

use crate::executor_class::{ExecutorClass, TaskSpec};
use std::future::Future;
use std::pin::Pin;
use urace_authority::AuthorizationDecision;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Output produced by an executor.
#[derive(Debug, Clone, PartialEq)]
pub enum ExecutorOutput {
    /// Plain text (NativeProcess, LLMApi summary).
    Text(String),
    /// Structured JSON (AIAgent work-output payloads).
    Json(serde_json::Value),
    /// No output (failure, dry-run, or intentionally empty).
    Empty,
}

impl ExecutorOutput {
    /// Return the text content if this is a `Text` variant, otherwise `None`.
    pub fn as_text(&self) -> Option<&str> {
        if let Self::Text(s) = self {
            Some(s.as_str())
        } else {
            None
        }
    }
}

/// Result returned by `Executor::execute`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExecutorResult {
    pub output: ExecutorOutput,
    pub class: ExecutorClass,
    pub success: bool,
    pub error_message: Option<String>,
}

/// Agnostic executor interface.
///
/// Implementations must be `Send + Sync` so they can be held in an `Arc` and
/// dispatched from async task contexts.
pub trait Executor: Send + Sync {
    /// Return the class of this executor (determines routing and validation).
    fn class(&self) -> ExecutorClass;

    /// Execute a task spec asynchronously using a pre-resolved authority decision.
    ///
    /// `decision` is resolved once by the caller (e.g. `HybridAIAgentRouter::route`)
    /// and threaded unchanged through every fallback attempt so adapters never
    /// re-request authority — preventing TOCTOU escalation on the fallback path.
    fn execute<'a>(
        &'a self,
        spec: &'a TaskSpec,
        decision: &'a AuthorizationDecision,
    ) -> BoxFuture<'a, ExecutorResult>;

    /// Maximum milliseconds the router waits for `execute` to complete.
    ///
    /// Override per-adapter when the upstream API has a known tighter SLA.
    /// Default: 120 000 ms (2 minutes), matching `ExecutorParams::request_timeout_secs`.
    fn default_timeout_ms(&self) -> u64 {
        120_000
    }

    /// Returns true if this executor is already wrapped by `BudgetedExecutor`.
    /// Used by `resource_budget::budgeted()` to prevent double-wrapping.
    fn is_budgeted(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor_class::ExecutorClass;

    struct MockExecutor(ExecutorClass);

    impl Executor for MockExecutor {
        fn class(&self) -> ExecutorClass {
            self.0.clone()
        }

        fn execute<'a>(
            &'a self,
            _spec: &'a TaskSpec,
            _decision: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            Box::pin(async move {
                ExecutorResult {
                    output: ExecutorOutput::Text("ok".into()),
                    class: self.0.clone(),
                    success: true,
                    error_message: None,
                }
            })
        }
    }

    #[test]
    fn executor_trait_basic_impl() {
        let mock = MockExecutor(ExecutorClass::NativeProcess);
        assert_eq!(mock.class(), ExecutorClass::NativeProcess);
    }

    #[test]
    fn default_timeout_ms_is_120_seconds() {
        // Any type that impls Executor inherits 120_000ms default.
        struct Stub;
        impl Executor for Stub {
            fn class(&self) -> ExecutorClass {
                ExecutorClass::AIAgent
            }
            fn execute<'a>(
                &'a self,
                _spec: &'a TaskSpec,
                _decision: &'a AuthorizationDecision,
            ) -> BoxFuture<'a, ExecutorResult> {
                Box::pin(async {
                    ExecutorResult {
                        output: ExecutorOutput::Empty,
                        class: ExecutorClass::AIAgent,
                        success: true,
                        error_message: None,
                    }
                })
            }
        }
        assert_eq!(Stub.default_timeout_ms(), 120_000);
    }

    #[tokio::test]
    async fn executor_trait_execute_returns_ok() {
        let mock = MockExecutor(ExecutorClass::NativeProcess);
        let spec = TaskSpec::new("g1", "native_run");
        let decision = AuthorizationDecision::Allow;
        let result = mock.execute(&spec, &decision).await;
        assert!(result.success);
        assert_eq!(result.output, ExecutorOutput::Text("ok".into()));
    }
}
