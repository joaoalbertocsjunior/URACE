//! Thin OpenAI-compatible `/v1/chat/completions` adapter.
//!
//! Used for clarification escalation, capability tag matching, and outcome
//! summarization when a non-Anthropic endpoint is configured.

use anyhow::Result;
use serde::Deserialize;

const DEFAULT_MODEL: &str = "gpt-4o-mini";
const DEFAULT_TIMEOUT_SECS: u64 = 10;

/// Adapter for any OpenAI-compatible completions endpoint.
#[derive(Debug, Clone)]
pub struct LlmApiAdapter {
    pub endpoint: String,
    pub api_key: Option<String>,
    pub timeout_secs: u64,
}

#[derive(Deserialize)]
struct OaiResponse {
    choices: Vec<OaiChoice>,
}
#[derive(Deserialize)]
struct OaiChoice {
    message: OaiMessage,
}
#[derive(Deserialize)]
struct OaiMessage {
    content: String,
}

impl LlmApiAdapter {
    pub fn new(endpoint: impl Into<String>, api_key: Option<String>, timeout_secs: u64) -> Self {
        LlmApiAdapter {
            endpoint: endpoint.into(),
            api_key,
            timeout_secs,
        }
    }

    pub fn has_key(&self) -> bool {
        self.api_key.is_some()
    }

    /// Create from `FALLBACK_LLM_ENDPOINT` env var; returns `None` when unset.
    pub fn from_env() -> Option<Self> {
        let endpoint = std::env::var("FALLBACK_LLM_ENDPOINT").ok()?;
        if endpoint.trim().is_empty() {
            return None;
        }
        let api_key = std::env::var("FALLBACK_LLM_API_KEY").ok();
        Some(Self::new(endpoint, api_key, DEFAULT_TIMEOUT_SECS))
    }

    /// Send a single-turn chat completion request.
    pub async fn complete(&self, system: &str, user: &str) -> Result<String> {
        let url = format!(
            "{}/v1/chat/completions",
            self.endpoint.trim_end_matches('/')
        );
        let body = serde_json::json!({
            "model": DEFAULT_MODEL,
            "max_tokens": 512,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user}
            ]
        });

        let mut req = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(self.timeout_secs))
            .build()?
            .post(&url)
            .json(&body);

        if let Some(key) = &self.api_key {
            req = req.bearer_auth(key);
        }

        let resp = req.send().await?;
        anyhow::ensure!(
            resp.status().is_success(),
            "LLM API error: {}",
            resp.status()
        );

        let oai: OaiResponse = resp.json().await?;
        oai.choices
            .into_iter()
            .next()
            .map(|c| c.message.content)
            .ok_or_else(|| anyhow::anyhow!("empty choices in LLM response"))
    }

    pub async fn escalate_clarification(&self, intent: &str) -> Result<String> {
        self.complete(
            "You are a goal-intent clarifier. Given ambiguous operator intent, \
             return one short clarification question (≤20 words). JSON: {\"question\": \"...\"}",
            intent,
        )
        .await
    }

    pub async fn match_capability_tag(&self, description: &str) -> Result<String> {
        self.complete(
            "Return the single best capability tag for the description. \
             Tags: executor|coverage|performance|memory|cost|security|documentation|testing|general. \
             JSON: {\"tag\": \"<tag>\"}",
            description,
        )
        .await
    }

    pub async fn summarize_outcome(&self, output: &str) -> Result<String> {
        self.complete(
            "Summarize the following executor output in one sentence (≤30 words). \
             JSON: {\"summary\": \"...\"}",
            output,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn llm_api_adapter_new_stores_fields() {
        let a = LlmApiAdapter::new("http://localhost:8080", Some("key".into()), 5);
        assert_eq!(a.endpoint, "http://localhost:8080");
        assert_eq!(a.api_key.as_deref(), Some("key"));
        assert_eq!(a.timeout_secs, 5);
    }

    #[test]
    fn llm_api_adapter_has_key() {
        let a = LlmApiAdapter::new("https://api.anthropic.com", Some("k".into()), 10);
        assert!(a.has_key());
    }

    #[test]
    fn llm_api_adapter_no_key() {
        let a = LlmApiAdapter::new("https://api.example.com", None, 10);
        assert!(!a.has_key());
    }

    #[test]
    fn llm_api_adapter_from_env_returns_none_when_unset() {
        std::env::remove_var("FALLBACK_LLM_ENDPOINT");
        assert!(LlmApiAdapter::from_env().is_none());
    }

    #[tokio::test]
    async fn llm_api_adapter_complete_returns_err_on_connection_refused() {
        let adapter = LlmApiAdapter::new("http://127.0.0.1:19998", None, 1);
        let result = adapter.complete("sys", "user msg").await;
        assert!(
            result.is_err(),
            "connection-refused endpoint must return Err"
        );
    }
}
