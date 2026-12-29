//! G217 — HybridAIAgentRouter.
//!
//! Routes tasks to executors based on capability dimension scores.
//! Falls back to the next-best available executor when the preferred one fails.

use crate::capability_profile::{CapabilityDimension, ProfileRegistry};
use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{Executor, ExecutorOutput, ExecutorResult};
use std::collections::HashMap;
use std::sync::Arc;
use urace_authority::AuthorizationDecision;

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

    /// Build a router with the default adapters wired from environment variables,
    /// subject to per-adapter cargo features.
    ///
    /// Registration policy — "soft" presence:
    /// * `executor-claude` (default on): always register `ClaudeAgentAdapter::from_env()`.
    ///   When `ANTHROPIC_API_KEY` is absent, the adapter returns a failure result
    ///   at `execute` time and the router falls through to the next-ranked executor.
    /// * `executor-codex` (default on): register `CodexAdapter::from_env()` only
    ///   when `CODEX_ENDPOINT` is set (no endpoint, no registration).
    /// * `executor-openai` (default off): register `OpenAiAdapter::from_env()` only
    ///   when `OPENAI_API_KEY` is set.
    ///
    /// The router never fails hard on a missing API key — it just advances to the
    /// next adapter in rank order (see `route`).
    pub fn with_default_adapters() -> Self {
        let mut router = Self::new(ProfileRegistry::default_registry());

        #[cfg(feature = "executor-claude")]
        {
            let adapter = crate::claude_agent_adapter::ClaudeAgentAdapter::from_env();
            router.register("claude", Arc::new(adapter));
        }

        #[cfg(feature = "executor-codex")]
        {
            if let Some(adapter) = crate::codex_adapter::CodexAdapter::from_env() {
                router.register("codex", Arc::new(adapter));
            }
        }

        #[cfg(feature = "executor-openai")]
        {
            if std::env::var("OPENAI_API_KEY").is_ok() {
                let adapter = crate::openai_adapter::OpenAiAdapter::from_env();
                router.register("openai", Arc::new(adapter));
            }
        }

        router
    }

    /// Register an executor under a logical agent ID.
    pub fn register(&mut self, agent_id: impl Into<String>, executor: Arc<dyn Executor>) {
        self.executors.insert(agent_id.into(), executor);
    }

    /// Number of registered executors.
    pub fn executor_count(&self) -> usize {
        self.executors.len()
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

    /// Route a task to the best available executor using a pre-resolved authority decision.
    ///
    /// `decision` is resolved once by the caller and threaded unchanged through every
    /// fallback attempt — adapters must not re-request authority, preventing TOCTOU
    /// escalation on the fallback path (audit C3).
    ///
    /// Tries executors in descending score order for the inferred dimension.
    /// Returns the first successful result; if all fail (or none are registered),
    /// returns a failure result.
    pub async fn route(&self, spec: &TaskSpec, decision: &AuthorizationDecision) -> ExecutorResult {
        let dim = Self::preferred_dimension(spec);

        // Build ranked list: highest capability score first.
        let mut ranked: Vec<(&str, f64)> = self
            .registry
            .all()
            .iter()
            .map(|p| (p.agent_id.as_str(), p.score(&dim)))
            .collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        for (agent_id, _score) in &ranked {
            if let Some(exec) = self.executors.get(*agent_id) {
                let result = exec.execute(spec, decision).await;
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
    pub async fn route_subtask(
        &self,
        spec: &TaskSpec,
        decision: &AuthorizationDecision,
    ) -> ExecutorResult {
        self.route(spec, decision).await
    }

    /// Dispatch up to `n` executors in parallel (ranked by capability score for
    /// the inferred dimension) and return the highest-scoring successful result.
    ///
    /// `decision` is resolved once by the caller and shared across all parallel
    /// executors — adapters must not re-request authority (TOCTOU, audit C3).
    ///
    /// If all fail (or no executors are registered), returns a failure result.
    pub async fn route_ensemble(
        &self,
        spec: &TaskSpec,
        decision: &AuthorizationDecision,
        n: usize,
    ) -> ExecutorResult {
        let dim = Self::preferred_dimension(spec);

        let mut ranked: Vec<(&str, f64)> = self
            .registry
            .all()
            .iter()
            .map(|p| (p.agent_id.as_str(), p.score(&dim)))
            .collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        // H6: wrap each member with a RuntimeBudget before ensemble dispatch so
        // per-member wall-time and memory caps are enforced uniformly.
        let picks: Vec<Arc<dyn Executor>> = ranked
            .into_iter()
            .take(n)
            .filter_map(|(id, _)| self.executors.get(id).cloned())
            .map(|e| {
                crate::resource_budget::budgeted(
                    e,
                    crate::resource_budget::RuntimeBudget::default(),
                )
            })
            .collect();

        crate::ensemble::route_ensemble(&picks, spec, decision, picks.len()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor_class::ExecutorClass;
    use crate::executor_trait::{BoxFuture, ExecutorOutput, ExecutorResult};
    use std::sync::Mutex as StdMutex;
    use urace_authority::AuthorizationDecision;

    /// Local mock executor for router tests only.
    struct MockExecutor {
        agent_id: String,
        always_success: bool,
        /// Records each decision variant name observed by execute().
        observed_decisions: StdMutex<Vec<String>>,
    }

    impl MockExecutor {
        fn new(agent_id: impl Into<String>, always_success: bool) -> Self {
            Self {
                agent_id: agent_id.into(),
                always_success,
                observed_decisions: StdMutex::new(Vec::new()),
            }
        }
    }

    impl Executor for MockExecutor {
        fn class(&self) -> ExecutorClass {
            ExecutorClass::AIAgent
        }

        fn execute<'a>(
            &'a self,
            _spec: &'a TaskSpec,
            decision: &'a AuthorizationDecision,
        ) -> BoxFuture<'a, ExecutorResult> {
            // Record the decision variant so tests can assert propagation.
            let variant = match decision {
                AuthorizationDecision::Allow => "Allow",
                AuthorizationDecision::AllowBounded { .. } => "AllowBounded",
                AuthorizationDecision::Deny(_) => "Deny",
                AuthorizationDecision::Escalate(_) => "Escalate",
            }
            .to_owned();
            self.observed_decisions.lock().unwrap().push(variant);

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
        let decision = AuthorizationDecision::Allow;
        let result = router.route(&spec, &decision).await;
        assert!(result.success, "router should return success from claude");
    }

    #[tokio::test]
    async fn subtask_routes_independently() {
        let registry = ProfileRegistry::default_registry();
        let mut router = HybridAIAgentRouter::new(registry);
        router.register("claude", Arc::new(MockExecutor::new("claude", true)));

        let spec1 = TaskSpec::new("g1", "code_generation");
        let spec2 = TaskSpec::new("g2", "review");
        let decision = AuthorizationDecision::Allow;

        let r1 = router.route_subtask(&spec1, &decision).await;
        let r2 = router.route_subtask(&spec2, &decision).await;

        assert!(r1.success, "spec1 should succeed");
        assert!(r2.success, "spec2 should succeed");
    }

    #[tokio::test]
    async fn router_returns_failure_when_no_executors() {
        let registry = ProfileRegistry::default_registry();
        let router = HybridAIAgentRouter::new(registry);

        let spec = TaskSpec::new("g1", "planning");
        let decision = AuthorizationDecision::Allow;
        let result = router.route(&spec, &decision).await;
        assert!(!result.success);
        assert!(result
            .error_message
            .as_deref()
            .unwrap_or("")
            .contains("no available executor"));
    }

    /// C3: primary decision is threaded unchanged to every fallback executor.
    ///
    /// Two mock executors: primary fails, fallback succeeds.
    /// Both must observe the identical decision variant that was passed to `route`.
    #[tokio::test]
    async fn fallback_preserves_primary_decision() {
        let registry = ProfileRegistry::default_registry();
        let mut router = HybridAIAgentRouter::new(registry);

        // Register primary (fails) at a score that places it first for "planning".
        // We use agent IDs that match the default ProfileRegistry entries so scores apply.
        let primary: Arc<MockExecutor> = Arc::new(MockExecutor::new("openhands", false));
        let fallback: Arc<MockExecutor> = Arc::new(MockExecutor::new("claude", true));
        router.register("openhands", Arc::clone(&primary) as Arc<dyn Executor>);
        router.register("claude", Arc::clone(&fallback) as Arc<dyn Executor>);

        let spec = TaskSpec::new("g1", "planning");
        let decision = AuthorizationDecision::Allow;
        let result = router.route(&spec, &decision).await;
        assert!(result.success, "fallback executor should succeed");

        // Both executors that were tried must have seen exactly "Allow".
        let primary_seen = primary.observed_decisions.lock().unwrap();
        let fallback_seen = fallback.observed_decisions.lock().unwrap();

        // At least the fallback was called; if primary was tried it must also see Allow.
        assert!(
            !fallback_seen.is_empty(),
            "fallback executor must have been called"
        );
        for seen in primary_seen.iter().chain(fallback_seen.iter()) {
            assert_eq!(
                seen, "Allow",
                "every executor must observe the same Allow decision"
            );
        }
    }
}
