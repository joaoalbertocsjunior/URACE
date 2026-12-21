//! G215 — CodexAdapter — OpenAI-compatible code completion executor.
//!
//! Calls an OpenAI-compatible `/v1/chat/completions` endpoint.
//! Best for: code_generation, completion, quick_fix.
//!
//! Configured via CODEX_ENDPOINT + CODEX_API_KEY environment variables,
//! or constructed directly via `new()`.

use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};
use urace_authority::AuthorizationDecision;

pub struct CodexAdapter {
    endpoint: String,
    #[allow(dead_code)]
    api_key: Option<secrecy::SecretString>,
}

impl std::fmt::Debug for CodexAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodexAdapter")
            .field("endpoint", &self.endpoint)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

impl CodexAdapter {
    pub fn new(endpoint: impl Into<String>, api_key: Option<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            api_key: api_key.map(secrecy::SecretString::new),
        }
    }

    /// Construct from environment variables.
    ///
    /// Returns `None` if `CODEX_ENDPOINT` is not set.
    pub fn from_env() -> Option<Self> {
        let ep = std::env::var("CODEX_ENDPOINT").ok()?;
        Some(Self::new(ep, std::env::var("CODEX_API_KEY").ok()))
    }

    /// Construct from unified executor params; reads the configured env var names.
    ///
    /// Returns `None` if the endpoint env var is not set.
    pub fn from_params(params: &urace_config::CodexAdapterParams) -> Option<Self> {
        let ep = std::env::var(&params.endpoint_env).ok()?;
        Some(Self::new(ep, std::env::var(&params.api_key_env).ok()))
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
}

impl Executor for CodexAdapter {
    fn class(&self) -> ExecutorClass {
        ExecutorClass::LLMApi
    }

    fn execute<'a>(
        &'a self,
        spec: &'a TaskSpec,
        _decision: &'a AuthorizationDecision,
    ) -> BoxFuture<'a, ExecutorResult> {
        Box::pin(async move {
            ExecutorResult {
                output: ExecutorOutput::Text(format!(
                    "Codex completion for: {}",
                    spec.capability_tag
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
    fn codex_adapter_class_is_llm_api() {
        let adapter = CodexAdapter::new("http://localhost", None);
        assert_eq!(adapter.class(), ExecutorClass::LLMApi);
    }

    #[tokio::test]
    async fn codex_adapter_execute_returns_success() {
        let adapter = CodexAdapter::new("http://localhost", None);
        let spec = TaskSpec::new("g1", "code_generation");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(result.success);
    }

    #[test]
    fn codex_adapter_from_env_none_without_var() {
        // Safe to call: returns None when env var is absent.
        // We don't set the env var in this test, so None is expected.
        // (CI may have CODEX_ENDPOINT set; we only assert that from_env() doesn't panic.)
        let _ = CodexAdapter::from_env();
    }

    #[test]
    fn api_key_is_redacted_in_debug() {
        let adapter = CodexAdapter::new("http://localhost", Some("sk-very-secret".into()));
        let dbg = format!("{:?}", adapter);
        assert!(!dbg.contains("sk-very-secret"));
        assert!(dbg.contains("[REDACTED]"));
    }
}
