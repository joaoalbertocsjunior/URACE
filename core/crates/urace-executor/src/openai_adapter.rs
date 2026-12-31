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
use std::time::Duration;
use urace_authority::AuthorizationDecision;

const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";
const DEFAULT_TIMEOUT_SECS: u64 = 120;

pub struct OpenAiAdapter {
    api_key: Option<secrecy::SecretString>,
    base_url: String,
    model: String,
    timeout_secs: u64,
    client: reqwest::Client,
}

impl std::fmt::Debug for OpenAiAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiAdapter")
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("base_url", &self.base_url)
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

impl OpenAiAdapter {
    pub fn new(api_key: Option<String>) -> Self {
        Self {
            api_key: api_key.map(secrecy::SecretString::new),
            base_url: DEFAULT_BASE_URL.into(),
            model: "gpt-4o-mini".into(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            client: build_client(DEFAULT_TIMEOUT_SECS),
        }
    }

    /// Construct from the `OPENAI_API_KEY` environment variable.
    pub fn from_env() -> Self {
        Self::new(std::env::var("OPENAI_API_KEY").ok())
    }

    /// Construct from unified executor params; reads the configured env var name.
    pub fn from_params(params: &urace_config::OpenAiAdapterParams) -> Self {
        let api_key = std::env::var(&params.api_key_env).ok();
        let base_url = params
            .base_url
            .clone()
            .unwrap_or_else(|| DEFAULT_BASE_URL.into());
        let timeout_secs = params.timeout_secs;
        Self {
            api_key: api_key.map(secrecy::SecretString::new),
            base_url,
            model: params.model.clone(),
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
            let Some(api_key) = self.api_key.as_ref() else {
                return ExecutorResult {
                    output: ExecutorOutput::Empty,
                    class: ExecutorClass::LLMApi,
                    success: false,
                    error_message: Some("OPENAI_API_KEY not set".into()),
                };
            };

            let prompt_body = crate::adapter_http::build_prompt(spec);

            let body = serde_json::json!({
                "model": self.model,
                "max_tokens": spec.max_tokens,
                "messages": [{"role": "user", "content": prompt_body}],
            });

            let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));

            use secrecy::ExposeSecret;
            let resp = match self
                .client
                .post(&url)
                .header(
                    "Authorization",
                    format!("Bearer {}", api_key.expose_secret()),
                )
                .header("content-type", "application/json")
                .json(&body)
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    return ExecutorResult {
                        output: ExecutorOutput::Empty,
                        class: ExecutorClass::LLMApi,
                        success: false,
                        error_message: Some(format!("openai transport error: {e}")),
                    };
                }
            };

            let status = resp.status();
            if !status.is_success() {
                return ExecutorResult {
                    output: ExecutorOutput::Empty,
                    class: ExecutorClass::LLMApi,
                    success: false,
                    error_message: Some(format!("openai http {status}")),
                };
            }

            let json: serde_json::Value = match resp.json().await {
                Ok(v) => v,
                Err(e) => {
                    return ExecutorResult {
                        output: ExecutorOutput::Empty,
                        class: ExecutorClass::LLMApi,
                        success: false,
                        error_message: Some(format!("openai decode error: {e}")),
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

    struct MockOpenAi {
        base_url: String,
        _shutdown: oneshot::Sender<()>,
    }

    async fn start_mock() -> MockOpenAi {
        async fn chat() -> Json<Value> {
            Json(json!({
                "choices": [{"message": {"content": "mocked openai text"}}]
            }))
        }
        let app = Router::new().route("/chat/completions", post(chat));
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
        MockOpenAi {
            base_url: format!("http://127.0.0.1:{port}"),
            _shutdown: tx,
        }
    }

    async fn start_mock_500() -> MockOpenAi {
        async fn chat() -> (axum::http::StatusCode, &'static str) {
            (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "boom")
        }
        let app = Router::new().route("/chat/completions", post(chat));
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
        MockOpenAi {
            base_url: format!("http://127.0.0.1:{port}"),
            _shutdown: tx,
        }
    }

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
        let mock = start_mock().await;
        std::env::set_var("OPENAI_TEST_KEY_MOCK", "test-key");
        let params = urace_config::OpenAiAdapterParams {
            api_key_env: "OPENAI_TEST_KEY_MOCK".into(),
            base_url: Some(mock.base_url.clone()),
            model: "gpt-4o-mini".into(),
            timeout_secs: 30,
        };
        let adapter = OpenAiAdapter::from_params(&params);
        let spec = TaskSpec::new("g2", "quick_fix");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(result.success, "expected success, got {:?}", result);
        match result.output {
            ExecutorOutput::Text(t) => assert_eq!(t, "mocked openai text"),
            other => panic!("expected Text output, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn openai_adapter_http_500_returns_failure() {
        let mock = start_mock_500().await;
        std::env::set_var("OPENAI_TEST_KEY_MOCK_500", "test-key");
        let params = urace_config::OpenAiAdapterParams {
            api_key_env: "OPENAI_TEST_KEY_MOCK_500".into(),
            base_url: Some(mock.base_url.clone()),
            model: "gpt-4o-mini".into(),
            timeout_secs: 30,
        };
        let adapter = OpenAiAdapter::from_params(&params);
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
