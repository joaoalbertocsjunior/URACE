//! OllamaAdapter — native-API local-inference executor.
//!
//! Sibling of `OpenAiAdapter`. Dispatches to a local Ollama daemon's
//! `/api/chat` endpoint (default `http://127.0.0.1:11434`). No API key —
//! Ollama binds to loopback by default; adapter still surfaces transport
//! errors as a failure result instead of panicking so the hybrid router
//! can fall back cleanly when the daemon is down.
//!
//! Best for: air-gapped development, offline qualification, cost-free
//! inference on self-hosted models (llama3, codellama, qwen, etc.).

use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};
use std::time::Duration;
use urace_authority::AuthorizationDecision;

const DEFAULT_BASE_URL: &str = "http://127.0.0.1:11434";
const DEFAULT_TIMEOUT_SECS: u64 = 600;

pub struct OllamaAdapter {
    base_url: String,
    model: String,
    timeout_secs: u64,
    client: reqwest::Client,
}

impl std::fmt::Debug for OllamaAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OllamaAdapter")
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

impl OllamaAdapter {
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.into(),
            model: model.into(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            client: build_client(DEFAULT_TIMEOUT_SECS),
        }
    }

    /// Construct from unified executor params.
    pub fn from_params(params: &urace_config::OllamaAdapterParams) -> Self {
        Self {
            base_url: params.base_url.clone(),
            model: params.model.clone(),
            timeout_secs: params.timeout_secs,
            client: build_client(params.timeout_secs),
        }
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }
}

impl Executor for OllamaAdapter {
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

            // Ollama /api/chat body — non-streaming so we read a single JSON
            // response instead of newline-delimited chunks.
            let body = serde_json::json!({
                "model": self.model,
                "messages": [{"role": "user", "content": prompt_body}],
                "stream": false,
                "options": {
                    "num_predict": spec.max_tokens as i64,
                },
            });

            let url = format!("{}/api/chat", self.base_url.trim_end_matches('/'));

            let resp = match self
                .client
                .post(&url)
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
                        error_message: Some(format!("ollama transport error: {e}")),
                    };
                }
            };

            let status = resp.status();
            if !status.is_success() {
                return ExecutorResult {
                    output: ExecutorOutput::Empty,
                    class: ExecutorClass::LLMApi,
                    success: false,
                    error_message: Some(format!("ollama http {status}")),
                };
            }

            let json: serde_json::Value = match resp.json().await {
                Ok(v) => v,
                Err(e) => {
                    return ExecutorResult {
                        output: ExecutorOutput::Empty,
                        class: ExecutorClass::LLMApi,
                        success: false,
                        error_message: Some(format!("ollama decode error: {e}")),
                    };
                }
            };

            // Prefer /api/chat shape (`message.content`), fall back to /api/generate
            // shape (`response`) so the adapter stays compatible if the body is
            // retargeted at the simpler endpoint in future.
            let text = json
                .pointer("/message/content")
                .and_then(|v| v.as_str())
                .or_else(|| json.pointer("/response").and_then(|v| v.as_str()))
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

    struct MockOllama {
        base_url: String,
        _shutdown: oneshot::Sender<()>,
    }

    async fn start_mock() -> MockOllama {
        async fn chat() -> Json<Value> {
            Json(json!({
                "message": {"role": "assistant", "content": "mocked ollama text"},
                "done": true
            }))
        }
        let app = Router::new().route("/api/chat", post(chat));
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
        MockOllama {
            base_url: format!("http://127.0.0.1:{port}"),
            _shutdown: tx,
        }
    }

    async fn start_mock_500() -> MockOllama {
        async fn chat() -> (axum::http::StatusCode, &'static str) {
            (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "boom")
        }
        let app = Router::new().route("/api/chat", post(chat));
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
        MockOllama {
            base_url: format!("http://127.0.0.1:{port}"),
            _shutdown: tx,
        }
    }

    #[test]
    fn ollama_adapter_class_is_llm_api() {
        let adapter = OllamaAdapter::new("llama3");
        assert_eq!(adapter.class(), ExecutorClass::LLMApi);
    }

    #[test]
    fn ollama_from_params_applies_fields() {
        let params = urace_config::OllamaAdapterParams {
            base_url: "http://10.0.0.5:11434".into(),
            model: "codellama:7b-instruct".into(),
            timeout_secs: 900,
        };
        let adapter = OllamaAdapter::from_params(&params);
        assert_eq!(adapter.base_url(), "http://10.0.0.5:11434");
        assert_eq!(adapter.model(), "codellama:7b-instruct");
    }

    #[tokio::test]
    async fn ollama_adapter_mock_returns_success() {
        let mock = start_mock().await;
        let params = urace_config::OllamaAdapterParams {
            base_url: mock.base_url.clone(),
            model: "llama3".into(),
            timeout_secs: 30,
        };
        let adapter = OllamaAdapter::from_params(&params);
        let spec = TaskSpec::new("g1", "code_generation");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(result.success, "expected success, got {:?}", result);
        match result.output {
            ExecutorOutput::Text(t) => assert_eq!(t, "mocked ollama text"),
            other => panic!("expected Text output, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn ollama_adapter_http_500_returns_failure() {
        let mock = start_mock_500().await;
        let params = urace_config::OllamaAdapterParams {
            base_url: mock.base_url.clone(),
            model: "llama3".into(),
            timeout_secs: 30,
        };
        let adapter = OllamaAdapter::from_params(&params);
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

    #[tokio::test]
    async fn ollama_adapter_daemon_down_returns_failure() {
        // Pick a port almost certainly closed on loopback.
        let params = urace_config::OllamaAdapterParams {
            base_url: "http://127.0.0.1:1".into(),
            model: "llama3".into(),
            timeout_secs: 2,
        };
        let adapter = OllamaAdapter::from_params(&params);
        let spec = TaskSpec::new("g1", "code_generation");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(!result.success);
        assert!(result
            .error_message
            .as_deref()
            .unwrap_or("")
            .contains("ollama transport error"));
    }

    #[test]
    fn debug_impl_omits_secrets_section() {
        // Ollama has no API key; make sure Debug stays stable + does not
        // print prompts or hidden fields that could leak context.
        let adapter = OllamaAdapter::new("llama3");
        let dbg = format!("{:?}", adapter);
        assert!(dbg.contains("OllamaAdapter"));
        assert!(dbg.contains("127.0.0.1:11434"));
        assert!(!dbg.contains("api_key"));
    }
}
