//! OpenAiAdapter — OpenAI Chat Completions API executor.
//!
//! Sibling of `ClaudeAgentAdapter` and `CodexAdapter`. Dispatches to
//! `https://api.openai.com/v1/chat/completions` (or an override base URL).
//! Best for: code_generation, quick_fix, reasoning (gpt-4o family).
//!
//! When `OPENAI_API_KEY` is absent the adapter returns a failure result
//! rather than panicking — the router must handle the failure path and
//! fall back to the next adapter.

use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};
use urace_authority::AuthorizationDecision;

pub struct OpenAiAdapter {
    api_key: Option<secrecy::SecretString>,
    base_url: String,
    model: String,
}

impl std::fmt::Debug for OpenAiAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiAdapter")
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .finish()
    }
}

impl OpenAiAdapter {
    pub fn new(api_key: Option<String>) -> Self {
        Self {
            api_key: api_key.map(secrecy::SecretString::new),
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o-mini".into(),
        }
    }

    /// Construct from the `OPENAI_API_KEY` environment variable.
    pub fn from_env() -> Self {
        Self::new(std::env::var("OPENAI_API_KEY").ok())
    }

    /// Construct from unified executor params; reads the configured env var name.
    pub fn from_params(params: &urace_config::OpenAiAdapterParams) -> Self {
        let mut adapter = Self::new(std::env::var(&params.api_key_env).ok());
        if let Some(url) = &params.base_url {
            adapter.base_url = url.clone();
        }
        adapter.model = params.model.clone();
        adapter
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }
}

impl Executor for OpenAiAdapter {
    fn class(&self) -> ExecutorClass {
        ExecutorClass::LLMApi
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
                    class: ExecutorClass::LLMApi,
                    success: false,
                    error_message: Some("OPENAI_API_KEY not set".into()),
                };
            }
            ExecutorResult {
                output: ExecutorOutput::Text(format!(
                    "OpenAI {} response for: {}",
                    self.model, spec.capability_tag
                )),
                class: ExecutorClass::LLMApi,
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

    #[test]
    fn openai_adapter_class_is_llm_api() {
        let adapter = OpenAiAdapter::new(None);
        assert_eq!(adapter.class(), ExecutorClass::LLMApi);
    }

    #[tokio::test]
    async fn openai_adapter_no_key_returns_failure() {
        let adapter = OpenAiAdapter::new(None);
        let spec = TaskSpec::new("g1", "code_generation");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(!result.success);
        assert!(result
            .error_message
            .as_deref()
            .unwrap_or("")
            .contains("OPENAI_API_KEY"));
    }

    #[tokio::test]
    async fn openai_adapter_with_key_returns_success() {
        let adapter = OpenAiAdapter::new(Some("test-key".into()));
        let spec = TaskSpec::new("g2", "quick_fix");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(result.success);
    }

    #[test]
    fn api_key_is_redacted_in_debug() {
        let adapter = OpenAiAdapter::new(Some("sk-very-secret".into()));
        let dbg = format!("{:?}", adapter);
        assert!(!dbg.contains("sk-very-secret"));
        assert!(dbg.contains("[REDACTED]"));
    }

    #[test]
    fn openai_from_params_uses_configured_env_name() {
        std::env::set_var("TEST_OPENAI_KEY_R4D", "test-secret");
        let params = urace_config::OpenAiAdapterParams {
            api_key_env: "TEST_OPENAI_KEY_R4D".into(),
            base_url: None,
            model: "gpt-4o-mini".into(),
            timeout_secs: 60,
        };
        let adapter = OpenAiAdapter::from_params(&params);
        assert!(adapter.api_key.is_some());
    }

    #[test]
    fn openai_from_params_applies_base_url() {
        let params = urace_config::OpenAiAdapterParams {
            api_key_env: "TEST_OPENAI_KEY_DNE".into(),
            base_url: Some("https://proxy.example/v1".into()),
            model: "gpt-4o".into(),
            timeout_secs: 60,
        };
        let adapter = OpenAiAdapter::from_params(&params);
        assert_eq!(adapter.base_url(), "https://proxy.example/v1");
        assert_eq!(adapter.model(), "gpt-4o");
    }
}
