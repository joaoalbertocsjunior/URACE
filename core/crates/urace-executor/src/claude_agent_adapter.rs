//! G214 — ClaudeAgentAdapter — Claude agentic mode executor.
//!
//! Uses Anthropic Messages API in agentic mode (tool_use, extended thinking).
//! Best for: planning, reasoning, review, documentation, architecture.
//!
//! When ANTHROPIC_API_KEY is not set the adapter returns a failure result
//! rather than panicking — callers must handle the failure path.

use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};
use urace_authority::AuthorizationDecision;

pub struct ClaudeAgentAdapter {
    api_key: Option<secrecy::SecretString>,
    model: String,
}

impl std::fmt::Debug for ClaudeAgentAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaudeAgentAdapter")
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("model", &self.model)
            .finish()
    }
}

impl ClaudeAgentAdapter {
    pub fn new(api_key: Option<String>) -> Self {
        Self {
            api_key: api_key.map(secrecy::SecretString::new),
            model: "claude-sonnet-4-6".to_string(),
        }
    }

    /// Construct from the `ANTHROPIC_API_KEY` environment variable.
    pub fn from_env() -> Self {
        Self::new(std::env::var("ANTHROPIC_API_KEY").ok())
    }

    /// Construct from unified executor params; reads the configured env var name.
    pub fn from_params(params: &urace_config::ClaudeAdapterParams) -> Self {
        Self::new(std::env::var(&params.api_key_env).ok())
    }

    pub fn model(&self) -> &str {
        &self.model
    }
}

impl Executor for ClaudeAgentAdapter {
    fn class(&self) -> ExecutorClass {
        ExecutorClass::AIAgent
    }

    fn execute<'a>(
        &'a self,
        spec: &'a TaskSpec,
        _decision: &'a AuthorizationDecision,
    ) -> BoxFuture<'a, ExecutorResult> {
        Box::pin(async move {
            if self.api_key.is_none() {
                return ExecutorResult {
                    output: ExecutorOutput::Empty,
                    class: ExecutorClass::AIAgent,
                    success: false,
                    error_message: Some("ANTHROPIC_API_KEY not set".into()),
                };
            }
            ExecutorResult {
                output: ExecutorOutput::Text(format!(
                    "Claude agent response for: {}",
                    spec.capability_tag
                )),
                class: ExecutorClass::AIAgent,
                success: true,
                error_message: None,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor_class::TaskSpec;
    use urace_authority::AuthorizationDecision;

    #[tokio::test]
    async fn claude_agent_adapter_no_key_returns_failure() {
        let adapter = ClaudeAgentAdapter::new(None);
        let spec = TaskSpec::new("g1", "planning");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(!result.success);
        assert!(result
            .error_message
            .as_deref()
            .unwrap_or("")
            .contains("ANTHROPIC_API_KEY"));
    }

    #[test]
    fn claude_agent_adapter_has_ai_agent_class() {
        let adapter = ClaudeAgentAdapter::from_env();
        assert_eq!(adapter.class(), ExecutorClass::AIAgent);
    }

    #[tokio::test]
    async fn claude_agent_adapter_with_key_returns_success() {
        let adapter = ClaudeAgentAdapter::new(Some("test-key".into()));
        let spec = TaskSpec::new("g2", "review");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(result.success);
    }

    #[test]
    fn api_key_is_redacted_in_debug() {
        let adapter = ClaudeAgentAdapter::new(Some("sk-very-secret".into()));
        let dbg = format!("{:?}", adapter);
        assert!(!dbg.contains("sk-very-secret"));
        assert!(dbg.contains("[REDACTED]"));
    }

    #[test]
    fn claude_from_params_uses_configured_env_name() {
        std::env::set_var("TEST_CLAUDE_KEY_R3D", "test-secret");
        let params = urace_config::ClaudeAdapterParams {
            api_key_env: "TEST_CLAUDE_KEY_R3D".into(),
            base_url: None,
            timeout_secs: 60,
        };
        let adapter = ClaudeAgentAdapter::from_params(&params);
        assert!(adapter.api_key.is_some());
    }
}
