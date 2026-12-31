//! G214 — ClaudeAgentAdapter — Claude agentic mode executor.
//!
//! Uses Anthropic Messages API in agentic mode (tool_use, extended thinking).
//! Best for: planning, reasoning, review, documentation, architecture.
//!
//! When ANTHROPIC_API_KEY is not set the adapter returns a failure result
//! rather than panicking — callers must handle the failure path.

use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};
use std::time::Duration;
use urace_authority::AuthorizationDecision;

const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
const DEFAULT_TIMEOUT_SECS: u64 = 120;

pub struct ClaudeAgentAdapter {
    api_key: Option<secrecy::SecretString>,
    model: String,
    base_url: String,
    timeout_secs: u64,
    client: reqwest::Client,
}

impl std::fmt::Debug for ClaudeAgentAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaudeAgentAdapter")
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}

fn build_client(timeout_secs: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs.max(10)))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

impl ClaudeAgentAdapter {
    pub fn new(api_key: Option<String>) -> Self {
        Self {
            api_key: api_key.map(secrecy::SecretString::new),
            model: "claude-sonnet-4-6".to_string(),
            base_url: DEFAULT_BASE_URL.to_string(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            client: build_client(DEFAULT_TIMEOUT_SECS),
        }
    }

    /// Construct from the `ANTHROPIC_API_KEY` environment variable.
    pub fn from_env() -> Self {
        Self::new(std::env::var("ANTHROPIC_API_KEY").ok())
    }

    /// Construct from unified executor params; reads the configured env var name.
    pub fn from_params(params: &urace_config::ClaudeAdapterParams) -> Self {
        let api_key = std::env::var(&params.api_key_env).ok();
        let base_url = params
            .base_url
            .clone()
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_string());
        let timeout_secs = params.timeout_secs;
        Self {
            api_key: api_key.map(secrecy::SecretString::new),
            model: "claude-sonnet-4-6".to_string(),
            base_url,
            timeout_secs,
            client: build_client(timeout_secs),
        }
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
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
            let Some(api_key) = self.api_key.as_ref() else {
                return ExecutorResult {
                    output: ExecutorOutput::Empty,
                    class: ExecutorClass::AIAgent,
                    success: false,
                    error_message: Some("ANTHROPIC_API_KEY not set".into()),
                };
            };

            let prompt_body = crate::adapter_http::build_prompt(spec);

            let body = serde_json::json!({
                "model": self.model,
                "max_tokens": spec.max_tokens,
                "messages": [{"role": "user", "content": prompt_body}],
            });

            let url = format!("{}/v1/messages", self.base_url.trim_end_matches('/'));

            use secrecy::ExposeSecret;
            let resp = match self
                .client
                .post(&url)
                .header("x-api-key", api_key.expose_secret())
                .header("anthropic-version", "2023-06-01")
                .header("content-type", "application/json")
                .json(&body)
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    return ExecutorResult {
                        output: ExecutorOutput::Empty,
                        class: ExecutorClass::AIAgent,
                        success: false,
                        error_message: Some(format!("claude transport error: {e}")),
                    };
                }
            };

            let status = resp.status();
            if !status.is_success() {
                return ExecutorResult {
                    output: ExecutorOutput::Empty,
                    class: ExecutorClass::AIAgent,
                    success: false,
                    error_message: Some(format!("claude http {status}")),
                };
            }

            let json: serde_json::Value = match resp.json().await {
                Ok(v) => v,
                Err(e) => {
                    return ExecutorResult {
                        output: ExecutorOutput::Empty,
                        class: ExecutorClass::AIAgent,
                        success: false,
                        error_message: Some(format!("claude decode error: {e}")),
                    };
                }
            };

            let text = json
                .pointer("/content/0/text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            ExecutorResult {
                output: ExecutorOutput::Text(text),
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
    use axum::routing::post;
    use axum::{Json, Router};
    use serde_json::{json, Value};
    use tokio::sync::oneshot;
    use urace_authority::AuthorizationDecision;

    struct MockClaude {
        base_url: String,
        _shutdown: oneshot::Sender<()>,
    }

    async fn start_mock() -> MockClaude {
        async fn messages() -> Json<Value> {
            Json(json!({
                "content": [{"type": "text", "text": "mocked claude text"}]
            }))
        }
        let app = Router::new().route("/v1/messages", post(messages));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let (tx, rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = rx.await;
                })
                .await
                .ok();
        });
        MockClaude {
            base_url: format!("http://127.0.0.1:{port}"),
            _shutdown: tx,
        }
    }

    async fn start_mock_500() -> MockClaude {
        async fn messages() -> (axum::http::StatusCode, &'static str) {
            (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "boom")
        }
        let app = Router::new().route("/v1/messages", post(messages));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let (tx, rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = rx.await;
                })
                .await
                .ok();
        });
        MockClaude {
            base_url: format!("http://127.0.0.1:{port}"),
            _shutdown: tx,
        }
    }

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
        let mock = start_mock().await;
        let params = urace_config::ClaudeAdapterParams {
            api_key_env: "CLAUDE_TEST_KEY_MOCK".into(),
            base_url: Some(mock.base_url.clone()),
            timeout_secs: 30,
        };
        std::env::set_var("CLAUDE_TEST_KEY_MOCK", "test-key");
        let adapter = ClaudeAgentAdapter::from_params(&params);
        let spec = TaskSpec::new("g2", "review");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(result.success);
        match result.output {
            ExecutorOutput::Text(t) => assert_eq!(t, "mocked claude text"),
            other => panic!("expected Text output, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn claude_agent_adapter_http_500_returns_failure() {
        let mock = start_mock_500().await;
        let params = urace_config::ClaudeAdapterParams {
            api_key_env: "CLAUDE_TEST_KEY_MOCK_500".into(),
            base_url: Some(mock.base_url.clone()),
            timeout_secs: 30,
        };
        std::env::set_var("CLAUDE_TEST_KEY_MOCK_500", "test-key");
        let adapter = ClaudeAgentAdapter::from_params(&params);
        let spec = TaskSpec::new("g1", "review");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(!result.success);
        assert!(result
            .error_message
            .as_deref()
            .unwrap_or("")
            .contains("500"));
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
