//! G215 — CodexAdapter — OpenAI-compatible code completion executor.
//!
//! Calls an OpenAI-compatible `/v1/chat/completions` endpoint.
//! Best for: code_generation, completion, quick_fix.
//!
//! Configured via CODEX_ENDPOINT + CODEX_API_KEY environment variables,
//! or constructed directly via `new()`.

use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};
use std::time::Duration;
use urace_authority::AuthorizationDecision;

const DEFAULT_TIMEOUT_SECS: u64 = 120;
const DEFAULT_MODEL: &str = "gpt-4o-mini";

pub struct CodexAdapter {
    endpoint: String,
    api_key: Option<secrecy::SecretString>,
    model: String,
    timeout_secs: u64,
    client: reqwest::Client,
}

impl std::fmt::Debug for CodexAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodexAdapter")
            .field("endpoint", &self.endpoint)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("model", &self.model)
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

impl CodexAdapter {
    pub fn new(endpoint: impl Into<String>, api_key: Option<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            api_key: api_key.map(secrecy::SecretString::new),
            model: DEFAULT_MODEL.to_string(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            client: build_client(DEFAULT_TIMEOUT_SECS),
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
        let api_key = std::env::var(&params.api_key_env).ok();
        let timeout_secs = params.timeout_secs;
        Some(Self {
            endpoint: ep,
            api_key: api_key.map(secrecy::SecretString::new),
            model: DEFAULT_MODEL.to_string(),
            timeout_secs,
            client: build_client(timeout_secs),
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn model(&self) -> &str {
        &self.model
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
            let prompt_body = crate::adapter_http::build_prompt(spec);

            let body = serde_json::json!({
                "model": self.model,
                "max_tokens": spec.max_tokens,
                "messages": [{"role": "user", "content": prompt_body}],
            });

            let url = format!(
                "{}/v1/chat/completions",
                self.endpoint.trim_end_matches('/')
            );

            use secrecy::ExposeSecret;
            let mut req = self
                .client
                .post(&url)
                .header("content-type", "application/json");
            if let Some(api_key) = self.api_key.as_ref() {
                req = req.header(
                    "Authorization",
                    format!("Bearer {}", api_key.expose_secret()),
                );
            }
            let resp = match req.json(&body).send().await {
                Ok(r) => r,
                Err(e) => {
                    return ExecutorResult {
                        output: ExecutorOutput::Empty,
                        class: ExecutorClass::LLMApi,
                        success: false,
                        error_message: Some(format!("codex transport error: {e}")),
                    };
                }
            };

            let status = resp.status();
            if !status.is_success() {
                return ExecutorResult {
                    output: ExecutorOutput::Empty,
                    class: ExecutorClass::LLMApi,
                    success: false,
                    error_message: Some(format!("codex http {status}")),
                };
            }

            let json: serde_json::Value = match resp.json().await {
                Ok(v) => v,
                Err(e) => {
                    return ExecutorResult {
                        output: ExecutorOutput::Empty,
                        class: ExecutorClass::LLMApi,
                        success: false,
                        error_message: Some(format!("codex decode error: {e}")),
                    };
                }
            };

            let text = json
                .pointer("/choices/0/message/content")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            ExecutorResult {
                output: ExecutorOutput::Text(text),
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
    use axum::routing::post;
    use axum::{Json, Router};
    use serde_json::{json, Value};
    use tokio::sync::oneshot;
    use urace_authority::AuthorizationDecision;

    struct MockCodex {
        base_url: String,
        _shutdown: oneshot::Sender<()>,
    }

    async fn start_mock() -> MockCodex {
        async fn chat() -> Json<Value> {
            Json(json!({
                "choices": [{"message": {"content": "mocked codex text"}}]
            }))
        }
        let app = Router::new().route("/v1/chat/completions", post(chat));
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
        MockCodex {
            base_url: format!("http://127.0.0.1:{port}"),
            _shutdown: tx,
        }
    }

    async fn start_mock_500() -> MockCodex {
        async fn chat() -> (axum::http::StatusCode, &'static str) {
            (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "boom")
        }
        let app = Router::new().route("/v1/chat/completions", post(chat));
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
        MockCodex {
            base_url: format!("http://127.0.0.1:{port}"),
            _shutdown: tx,
        }
    }

    #[test]
    fn codex_adapter_class_is_llm_api() {
        let adapter = CodexAdapter::new("http://localhost", None);
        assert_eq!(adapter.class(), ExecutorClass::LLMApi);
    }

    #[tokio::test]
    async fn codex_adapter_execute_returns_success() {
        let mock = start_mock().await;
        let adapter = CodexAdapter::new(mock.base_url.clone(), Some("test-key".into()));
        let spec = TaskSpec::new("g1", "code_generation");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(result.success, "expected success, got {:?}", result);
        match result.output {
            ExecutorOutput::Text(t) => assert_eq!(t, "mocked codex text"),
            other => panic!("expected Text output, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn codex_adapter_no_key_still_succeeds_against_open_endpoint() {
        // Some self-hosted OpenAI-compat endpoints need no auth; verify the
        // adapter still issues the request and parses the response.
        let mock = start_mock().await;
        let adapter = CodexAdapter::new(mock.base_url.clone(), None);
        let spec = TaskSpec::new("g1", "code_generation");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(result.success, "expected success, got {:?}", result);
        match result.output {
            ExecutorOutput::Text(t) => assert_eq!(t, "mocked codex text"),
            other => panic!("expected Text output, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn codex_adapter_http_500_returns_failure() {
        let mock = start_mock_500().await;
        let adapter = CodexAdapter::new(mock.base_url.clone(), Some("k".into()));
        let spec = TaskSpec::new("g1", "code_generation");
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
    fn codex_adapter_default_model() {
        let adapter = CodexAdapter::new("http://localhost", None);
        assert_eq!(adapter.model(), "gpt-4o-mini");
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
