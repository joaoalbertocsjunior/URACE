//! G198 — LlmApiAdapter — OpenAI-compatible inference adapter.
//!
//! Used for clarification escalation, capability tag matching, and outcome
//! summarisation. Calls any OpenAI-compatible `/v1/chat/completions` endpoint.

/// An adapter for a single OpenAI-compatible LLM API endpoint.
#[derive(Debug, Clone)]
pub struct LlmApiAdapter {
    pub endpoint: String,
    pub api_key: Option<String>,
    /// Request timeout in seconds.
    pub timeout_secs: u64,
}

impl LlmApiAdapter {
    pub fn new(
        endpoint: impl Into<String>,
        api_key: Option<String>,
        timeout_secs: u64,
    ) -> Self {
        Self {
            endpoint: endpoint.into(),
            api_key,
            timeout_secs,
        }
    }

    pub fn has_key(&self) -> bool {
        self.api_key.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
