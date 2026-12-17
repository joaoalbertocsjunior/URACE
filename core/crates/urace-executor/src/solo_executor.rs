//! 25-A — SoloExecutor: local-only executor for solo mode operation.
//!
//! When P2P networking is disabled (`solo_mode = true`), all work is dispatched
//! through SoloExecutor.  It delegates to a `ClaudeAgentAdapter` when one is
//! configured; otherwise it returns a local no-op success result so the
//! acceptance path can proceed without network calls.

use crate::claude_agent_adapter::ClaudeAgentAdapter;
use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};

/// Solo-mode executor — dispatches work locally without P2P network calls.
///
/// Construction:
/// - `SoloExecutor::new()` — no-op fallback (always succeeds, empty output).
/// - `SoloExecutor::with_claude(adapter)` — delegates to `ClaudeAgentAdapter`.
pub struct SoloExecutor {
    inner: Option<ClaudeAgentAdapter>,
}

impl SoloExecutor {
    /// Create a SoloExecutor with no inner adapter.
    /// All executions return a successful no-op result.
    pub fn new() -> Self {
        Self { inner: None }
    }

    /// Create a SoloExecutor backed by a `ClaudeAgentAdapter`.
    pub fn with_claude(adapter: ClaudeAgentAdapter) -> Self {
        Self { inner: Some(adapter) }
    }
}

impl Default for SoloExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl Executor for SoloExecutor {
    fn class(&self) -> ExecutorClass {
        ExecutorClass::AIAgent
    }

    fn execute<'a>(&'a self, spec: &'a TaskSpec) -> BoxFuture<'a, ExecutorResult> {
        Box::pin(async move {
            match &self.inner {
                Some(adapter) => adapter.execute(spec).await,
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
    use crate::executor_class::TaskSpec;

    /// 25-A: SoloExecutor accepts a work item and returns a result without network calls.
    #[tokio::test]
    async fn test_solo_executor_dispatches_work() {
        let executor = SoloExecutor::new();
        let spec = TaskSpec::new("goal-1", "compute_hash");
        let result = executor.execute(&spec).await;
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
        let adapter = ClaudeAgentAdapter::new(None);
        let executor = SoloExecutor::with_claude(adapter);
        let spec = TaskSpec::new("goal-2", "planning");
        let result = executor.execute(&spec).await;
        // No API key → ClaudeAgentAdapter returns failure (graceful degradation).
        assert!(!result.success);
        assert!(result.error_message.as_deref().unwrap_or("").contains("ANTHROPIC_API_KEY"));
    }
}
