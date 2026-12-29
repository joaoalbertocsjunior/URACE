//! OpenAI Codex executor — calls the OpenAI Chat Completions API.
//!
//! Credential patterns in output are scanned using the same patterns as
//! [`crate::output_validator`].  Token counts are recorded from `response.usage`.

use crate::output_validator::scan_output_for_injections;

/// Errors from [`CodexExecutor`].
#[derive(Debug)]
pub enum CodexExecutorError {
    /// `OPENAI_API_KEY` environment variable is not set or is empty.
    MissingApiKey,
    /// The API key was rejected by OpenAI (HTTP 401).
    InvalidApiKey,
    /// OpenAI returned HTTP 429 (rate limited).
    RateLimited,
    /// HTTP transport or serialization error.
    HttpError(String),
    /// Output contained credential or injection patterns.
    OutputValidationFailed(String),
}

impl std::fmt::Display for CodexExecutorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CodexExecutorError::MissingApiKey => write!(f, "OPENAI_API_KEY is not set"),
            CodexExecutorError::InvalidApiKey => write!(f, "OPENAI_API_KEY is invalid (HTTP 401)"),
            CodexExecutorError::RateLimited => write!(f, "OpenAI API rate-limited (HTTP 429)"),
            CodexExecutorError::HttpError(msg) => write!(f, "HTTP error: {msg}"),
            CodexExecutorError::OutputValidationFailed(msg) => {
                write!(f, "Output validation failed: {msg}")
            }
        }
    }
}

impl std::error::Error for CodexExecutorError {}

/// Output from a successful `CodexExecutor::execute` call.
#[derive(Debug, Clone)]
pub struct CodexOutput {
    /// The text content returned by the model.
    pub content: String,
    /// Prompt tokens consumed (from `response.usage.prompt_tokens`).
    pub input_tokens: u64,
    /// Completion tokens generated (from `response.usage.completion_tokens`).
    pub output_tokens: u64,
    /// The model that was used (echoed from the response).
    pub model: String,
}

/// OpenAI Chat Completions endpoint.
const OPENAI_API_URL: &str = "https://api.openai.com/v1/chat/completions";

/// Default model.
const DEFAULT_MODEL: &str = "gpt-4o";

/// Executor that sends tasks to the OpenAI Chat Completions API.
pub struct CodexExecutor {
    api_key: secrecy::SecretString,
    model: String,
    client: reqwest::blocking::Client,
    timeout_secs: u64,
}

impl std::fmt::Debug for CodexExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodexExecutor")
            .field("api_key", &"[REDACTED]")
            .field("model", &self.model)
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}

impl CodexExecutor {
    /// Construct from explicit key, model, and timeout.
    pub fn new(api_key: impl Into<String>, model: impl Into<String>, timeout_secs: u64) -> Self {
        CodexExecutor {
            api_key: secrecy::SecretString::new(api_key.into()),
            model: model.into(),
            client: reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(timeout_secs.max(10)))
                .build()
                .unwrap_or_default(),
            timeout_secs,
        }
    }

    /// Construct by reading `OPENAI_API_KEY` from the environment.
    pub fn from_env() -> Result<Self, CodexExecutorError> {
        let key = std::env::var("OPENAI_API_KEY").map_err(|_| CodexExecutorError::MissingApiKey)?;
        if key.trim().is_empty() {
            return Err(CodexExecutorError::MissingApiKey);
        }
        Ok(Self::new(key, DEFAULT_MODEL, 60))
    }

    /// Execute a task via the OpenAI API.
    ///
    /// `task_type` is used for future model selection; currently passed as metadata.
    /// Output is scanned for credential and injection patterns before returning.
    pub fn execute(
        &self,
        prompt: &str,
        task_type: &str,
    ) -> Result<CodexOutput, CodexExecutorError> {
        let body = serde_json::json!({
            "model": self.model,
            "max_tokens": 4096,
            "messages": [
                {
                    "role": "system",
                    "content": format!(
                        "You are an expert assistant for {} tasks. Respond concisely and correctly.",
                        task_type
                    )
                },
                {"role": "user", "content": prompt}
            ]
        });

        use secrecy::ExposeSecret;
        let response = self
            .client
            .post(OPENAI_API_URL)
            .header(
                "Authorization",
                format!("Bearer {}", self.api_key.expose_secret()),
            )
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .map_err(|e| CodexExecutorError::HttpError(e.to_string()))?;

        let status = response.status();
        if status.as_u16() == 401 {
            return Err(CodexExecutorError::InvalidApiKey);
        }
        if status.as_u16() == 429 {
            return Err(CodexExecutorError::RateLimited);
        }
        if !status.is_success() {
            let err = response.text().unwrap_or_else(|_| status.to_string());
            return Err(CodexExecutorError::HttpError(format!(
                "HTTP {status}: {err}"
            )));
        }

        let resp_json: serde_json::Value = response
            .json()
            .map_err(|e| CodexExecutorError::HttpError(format!("decode failed: {e}")))?;

        // Extract content.
        let content = resp_json
            .pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        // Extract token usage.
        let input_tokens = resp_json
            .pointer("/usage/prompt_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let output_tokens = resp_json
            .pointer("/usage/completion_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);

        // Model echoed from response (may differ from requested on aliases).
        let model = resp_json
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or(&self.model)
            .to_string();

        // Output validation — scan for credential patterns and injections.
        // Uses the same credential patterns as the executor output_validator.
        let credential_patterns = ["Bearer ", "sk-", "ANTHROPIC_API_KEY", "AWS_SECRET"];
        for pat in &credential_patterns {
            if content.contains(pat) {
                return Err(CodexExecutorError::OutputValidationFailed(format!(
                    "credential pattern '{pat}' in output"
                )));
            }
        }

        // Check for prompt injection markers.
        let injection_errors = scan_output_for_injections(&content);
        if !injection_errors.is_empty() {
            return Err(CodexExecutorError::OutputValidationFailed(format!(
                "injection pattern detected: {:?}",
                injection_errors
            )));
        }

        let _ = self.timeout_secs; // used in client builder

        Ok(CodexOutput {
            content,
            input_tokens,
            output_tokens,
            model,
        })
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_key_returns_error() {
        let old = std::env::var("OPENAI_API_KEY").ok();
        std::env::remove_var("OPENAI_API_KEY");
        let result = CodexExecutor::from_env();
        assert!(matches!(result, Err(CodexExecutorError::MissingApiKey)));
        if let Some(v) = old {
            std::env::set_var("OPENAI_API_KEY", v);
        }
    }

    #[test]
    fn empty_key_returns_missing_error() {
        let old = std::env::var("OPENAI_API_KEY").ok();
        std::env::set_var("OPENAI_API_KEY", "");
        let result = CodexExecutor::from_env();
        assert!(matches!(result, Err(CodexExecutorError::MissingApiKey)));
        match old {
            Some(v) => std::env::set_var("OPENAI_API_KEY", v),
            None => std::env::remove_var("OPENAI_API_KEY"),
        }
    }

    #[test]
    fn credential_pattern_sk_rejected() {
        // Simulate what would happen if output contained a secret key.
        let content = "Here is a key: sk-proj-abc123".to_string();
        let credential_patterns = ["Bearer ", "sk-", "ANTHROPIC_API_KEY", "AWS_SECRET"];
        let found = credential_patterns.iter().any(|p| content.contains(p));
        assert!(found, "sk- pattern should be detected");
    }

    #[test]
    fn clean_output_passes_validation() {
        let content = "The answer is 42.".to_string();
        let credential_patterns = ["Bearer ", "sk-", "ANTHROPIC_API_KEY", "AWS_SECRET"];
        let found = credential_patterns.iter().any(|p| content.contains(p));
        assert!(!found);
        let injections = scan_output_for_injections(&content);
        assert!(injections.is_empty());
    }

    #[test]
    fn api_key_is_redacted_in_debug() {
        let executor = CodexExecutor::new("sk-very-secret", DEFAULT_MODEL, 60);
        let dbg = format!("{:?}", executor);
        assert!(!dbg.contains("sk-very-secret"));
        assert!(dbg.contains("[REDACTED]"));
    }
}
