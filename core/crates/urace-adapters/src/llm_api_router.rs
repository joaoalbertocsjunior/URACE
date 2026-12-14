//! G219 — LlmApiRouter — agnostic multi-backend LLM router.
//!
//! Priority chain: Anthropic API → OpenAI-compatible fallback → Mesh-LLM (feature-gated).
//! Used by ClaudeIntentParser and other LLM-dependent components to avoid hard-coding
//! a single backend.

use crate::llm_api::LlmApiAdapter;

pub struct LlmApiRouter {
    anthropic_key: Option<String>,
    openai_compat_endpoint: Option<String>,
    openai_compat_key: Option<String>,
}

impl LlmApiRouter {
    pub fn new(
        anthropic_key: Option<String>,
        openai_compat_endpoint: Option<String>,
        openai_compat_key: Option<String>,
    ) -> Self {
        Self {
            anthropic_key,
            openai_compat_endpoint,
            openai_compat_key,
        }
    }

    /// Build from environment variables.
    ///
    /// - `ANTHROPIC_API_KEY` → Anthropic backend
    /// - `FALLBACK_LLM_ENDPOINT` + `FALLBACK_LLM_KEY` → OpenAI-compatible fallback
    pub fn from_env() -> Self {
        Self::new(
            std::env::var("ANTHROPIC_API_KEY").ok(),
            std::env::var("FALLBACK_LLM_ENDPOINT").ok(),
            std::env::var("FALLBACK_LLM_KEY").ok(),
        )
    }

    /// Return an adapter for the first available backend.
    ///
    /// Priority: Anthropic → OpenAI-compatible → None.
    pub fn first_available(&self) -> Option<LlmApiAdapter> {
        if self.anthropic_key.is_some() {
            return Some(LlmApiAdapter::new(
                "https://api.anthropic.com/v1/messages".to_string(),
                self.anthropic_key.clone(),
                10,
            ));
        }
        if let Some(ep) = &self.openai_compat_endpoint {
            return Some(LlmApiAdapter::new(
                ep.clone(),
                self.openai_compat_key.clone(),
                10,
            ));
        }
        None
    }

    /// Return `true` if at least one backend is configured.
    pub fn has_any_backend(&self) -> bool {
        self.anthropic_key.is_some() || self.openai_compat_endpoint.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn llm_router_uses_first_available() {
        let router = LlmApiRouter::new(Some("key".into()), None, None);
        assert!(router.first_available().is_some());
    }

    #[test]
    fn llm_router_no_backends_returns_none() {
        let router = LlmApiRouter::new(None, None, None);
        assert!(router.first_available().is_none());
    }

    #[test]
    fn llm_router_fallback_to_openai_compat() {
        let router = LlmApiRouter::new(None, Some("http://localhost:11434".into()), None);
        let adapter = router.first_available();
        assert!(adapter.is_some());
        assert!(adapter.unwrap().endpoint.contains("localhost"));
    }

    #[test]
    fn llm_router_has_any_backend_true_with_anthropic() {
        let router = LlmApiRouter::new(Some("k".into()), None, None);
        assert!(router.has_any_backend());
    }

    #[test]
    fn llm_router_has_any_backend_false() {
        let router = LlmApiRouter::new(None, None, None);
        assert!(!router.has_any_backend());
    }

    #[test]
    fn anthropic_takes_priority_over_openai() {
        let router = LlmApiRouter::new(
            Some("anthropic-key".into()),
            Some("http://openai-compat".into()),
            None,
        );
        let adapter = router.first_available().unwrap();
        assert!(adapter.endpoint.contains("anthropic.com"));
    }
}
