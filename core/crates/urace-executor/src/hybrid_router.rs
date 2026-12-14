//! G217 — HybridAIAgentRouter.
//!
//! Routes tasks to executors based on capability dimension scores.
//! Falls back to the next-best available executor when the preferred one fails.

use crate::capability_profile::{CapabilityDimension, ProfileRegistry};
use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{Executor, ExecutorOutput, ExecutorResult};
use std::collections::HashMap;
use std::sync::Arc;

pub struct HybridAIAgentRouter {
    registry: ProfileRegistry,
    executors: HashMap<String, Arc<dyn Executor>>,
}

impl HybridAIAgentRouter {
    pub fn new(registry: ProfileRegistry) -> Self {
        Self {
            registry,
            executors: HashMap::new(),
        }
    }

    /// Register an executor under a logical agent ID.
    pub fn register(&mut self, agent_id: impl Into<String>, executor: Arc<dyn Executor>) {
        self.executors.insert(agent_id.into(), executor);
    }

    /// Infer the most relevant capability dimension from a task spec's tag.
    fn preferred_dimension(spec: &TaskSpec) -> CapabilityDimension {
        let tag = spec.capability_tag.to_lowercase();
        if tag.contains("plan") {
            CapabilityDimension::Planning
        } else if tag.contains("review") || tag.contains("audit") {
            CapabilityDimension::Review
        } else if tag.contains("doc") {
            CapabilityDimension::Documentation
        } else if tag.contains("fix") || tag.contains("patch") {
            CapabilityDimension::QuickFix
        } else if tag.contains("reason") || tag.contains("analyze") {
            CapabilityDimension::Reasoning
        } else {
            CapabilityDimension::CodeGeneration
        }
    }

    /// Route a task to the best available executor.
    ///
    /// Tries executors in descending score order for the inferred dimension.
    /// Returns the first successful result; if all fail (or none are registered),
    /// returns a failure result.
    pub async fn route(&self, spec: &TaskSpec) -> ExecutorResult {
        let dim = Self::preferred_dimension(spec);

        // Build ranked list: highest capability score first.
        let mut ranked: Vec<(&str, f64)> = self
            .registry
            .all()
            .iter()
            .map(|p| (p.agent_id.as_str(), p.score(&dim)))
            .collect();
        ranked.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        for (agent_id, _score) in &ranked {
            if let Some(exec) = self.executors.get(*agent_id) {
                let result = exec.execute(spec).await;
                if result.success {
                    return result;
                }
            }
        }

        ExecutorResult {
            output: ExecutorOutput::Empty,
            class: ExecutorClass::AIAgent,
            success: false,
            error_message: Some("no available executor".into()),
        }
    }

    /// Route a single subtask spec independently (same logic as `route`).
    pub async fn route_subtask(&self, spec: &TaskSpec) -> ExecutorResult {
        self.route(spec).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor_class::ExecutorClass;
    use crate::executor_trait::{BoxFuture, ExecutorOutput, ExecutorResult};

    /// Local mock executor for router tests only.
    struct MockExecutor {
        agent_id: String,
        always_success: bool,
    }

    impl MockExecutor {
        fn new(agent_id: impl Into<String>, always_success: bool) -> Self {
            Self {
                agent_id: agent_id.into(),
                always_success,
            }
        }
    }

    impl Executor for MockExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }

        fn execute<'a>(&'a self, _spec: &'a TaskSpec) -> BoxFuture<'a, ExecutorResult> {
            let success = self.always_success;
            let agent_id = self.agent_id.clone();
            Box::pin(async move {
                if success {
                    ExecutorResult {
                        output: ExecutorOutput::Text(format!("{} ok", agent_id)),
                        class: ExecutorClass::AIAgent,
                        success: true,
                        error_message: None,
                    }
                } else {
                    ExecutorResult {
                        output: ExecutorOutput::Empty,
                        class: ExecutorClass::AIAgent,
                        success: false,
                        error_message: Some(format!("{} failed", agent_id)),
                    }
                }
            })
        }
    }

    #[tokio::test]
    async fn hybrid_router_selects_correctly() {
        let registry = ProfileRegistry::default_registry();
        let mut router = HybridAIAgentRouter::new(registry);

        // "openhands" always fails; "claude" always succeeds.
        router.register("openhands", Arc::new(MockExecutor::new("openhands", false)));
        router.register("claude", Arc::new(MockExecutor::new("claude", true)));

        // "planning" dimension — claude scores 0.9, openhands 0.7 → claude tried first
        // But even if openhands is tried first, it fails and falls back to claude.
        let spec = TaskSpec::new("g1", "planning");
        let result = router.route(&spec).await;
        assert!(result.success, "router should return success from claude");
    }

    #[tokio::test]
    async fn subtask_routes_independently() {
        let registry = ProfileRegistry::default_registry();
        let mut router = HybridAIAgentRouter::new(registry);
        router.register("claude", Arc::new(MockExecutor::new("claude", true)));

        let spec1 = TaskSpec::new("g1", "code_generation");
        let spec2 = TaskSpec::new("g2", "review");

        let r1 = router.route_subtask(&spec1).await;
        let r2 = router.route_subtask(&spec2).await;

        assert!(r1.success, "spec1 should succeed");
        assert!(r2.success, "spec2 should succeed");
    }

    #[tokio::test]
    async fn router_returns_failure_when_no_executors() {
        let registry = ProfileRegistry::default_registry();
        let router = HybridAIAgentRouter::new(registry);

        let spec = TaskSpec::new("g1", "planning");
        let result = router.route(&spec).await;
        assert!(!result.success);
        assert!(result.error_message.as_deref().unwrap_or("").contains("no available executor"));
    }
}
