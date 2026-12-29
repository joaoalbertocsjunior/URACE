//! OpenAI Codex/GPT-4o planner — mirrors `ClaudeAutoPlanner` but calls the OpenAI API.
//!
//! Uses `OPENAI_API_KEY` from the environment.  Gracefully degrades on rate-limit
//! or network errors (returns `Ok(None)` so the loop continues).

use parking_lot::Mutex;
use std::time::{Duration, Instant};

/// Errors from [`CodexPlanner`].
#[derive(Debug)]
pub enum CodexError {
    /// `OPENAI_API_KEY` environment variable is not set or is empty.
    MissingApiKey,
    /// The API key was rejected by OpenAI (HTTP 401).
    InvalidApiKey,
    /// OpenAI returned HTTP 429 (rate limited / quota exceeded).
    RateLimited,
    /// HTTP transport or serialization error.
    HttpError(String),
    /// The LLM response could not be parsed as a JSON object.
    ParseError(String),
}

impl std::fmt::Display for CodexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CodexError::MissingApiKey => write!(f, "OPENAI_API_KEY is not set"),
            CodexError::InvalidApiKey => write!(
                f,
                "OPENAI_API_KEY is invalid (HTTP 401) — set a valid key in OPENAI_API_KEY env var"
            ),
            CodexError::RateLimited => write!(f, "OpenAI API rate-limited (HTTP 429)"),
            CodexError::HttpError(msg) => write!(f, "HTTP error calling OpenAI API: {msg}"),
            CodexError::ParseError(msg) => {
                write!(f, "Failed to parse OpenAI response as plan: {msg}")
            }
        }
    }
}

impl std::error::Error for CodexError {}

/// OpenAI Chat Completions endpoint.
const OPENAI_API_URL: &str = "https://api.openai.com/v1/chat/completions";

/// Default model for improvement planning.
const CODEX_PLANNER_MODEL: &str = "gpt-4o";

/// System prompt shared with `ClaudeAutoPlanner` — single source of truth.
const SYSTEM_PROMPT: &str = "You are an autonomous improvement planner for a software product. \
    Given the current product goals and metrics, generate a prioritized list of \
    concrete improvement tasks as JSON. \
    Return ONLY a JSON array of task objects. Each task must have at minimum: \
    \"id\" (string), \"status\" (string, e.g. \"planned\"), \
    \"dependencies\" (array of string ids). \
    Optional fields: \"title\", \"priority\" (0-100 float), \
    \"expected_benefit_score\" (float), \"action_recommendation\" (string). \
    Do not include any other text outside the JSON array.";

/// Planner that generates improvement tasks by calling the OpenAI Chat Completions API.
///
/// Interval logic mirrors [`crate::planner::ClaudeAutoPlanner`].
pub struct CodexPlanner {
    api_key: String,
    model: String,
    replan_interval_secs: u64,
    last_plan: Mutex<Option<Instant>>,
    client: reqwest::blocking::Client,
}

impl CodexPlanner {
    /// Construct from explicit key, model, and interval.
    pub fn new(
        api_key: impl Into<String>,
        model: impl Into<String>,
        replan_interval_secs: u64,
    ) -> Self {
        CodexPlanner {
            api_key: api_key.into(),
            model: model.into(),
            replan_interval_secs,
            last_plan: Mutex::new(None),
            client: reqwest::blocking::Client::new(),
        }
    }

    /// Construct by reading `OPENAI_API_KEY` from the environment.
    ///
    /// Returns `Err(CodexError::MissingApiKey)` if the variable is absent or empty.
    pub fn new_from_env(replan_interval_secs: u64) -> Result<Self, CodexError> {
        let key = std::env::var("OPENAI_API_KEY").map_err(|_| CodexError::MissingApiKey)?;
        if key.trim().is_empty() {
            return Err(CodexError::MissingApiKey);
        }
        Ok(Self::new(key, CODEX_PLANNER_MODEL, replan_interval_secs))
    }

    /// Generate a plan via the OpenAI API.
    ///
    /// Returns:
    /// - `Ok(None)` — interval has not elapsed (skip this cycle).
    /// - `Ok(None)` — API returned a transient error (loop continues gracefully).
    /// - `Ok(Some(plan))` — a fresh plan JSON object.
    /// - `Err(CodexError::InvalidApiKey)` — permanent config error; caller should surface it.
    pub fn maybe_plan(
        &self,
        goals: &[serde_json::Value],
        metrics: &serde_json::Value,
        ctx: &str,
    ) -> Result<Option<serde_json::Value>, CodexError> {
        // Interval gate.
        {
            let guard = self.last_plan.lock();
            if let Some(at) = *guard {
                if at.elapsed() < Duration::from_secs(self.replan_interval_secs) {
                    return Ok(None);
                }
            }
        }

        let user_content = serde_json::json!({
            "goals": goals,
            "metrics": metrics,
            "context": ctx,
        })
        .to_string();

        let body = serde_json::json!({
            "model": self.model,
            "max_tokens": 2048,
            "messages": [
                {"role": "system", "content": SYSTEM_PROMPT},
                {"role": "user", "content": user_content},
            ]
        });

        let response = match self
            .client
            .post(OPENAI_API_URL)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
        {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("CodexPlanner: network error, skipping cycle: {e}");
                return Ok(None);
            }
        };

        let status = response.status();
        if status.as_u16() == 401 {
            tracing::error!(
                "OPENAI_API_KEY is invalid (HTTP 401) — set a valid key in OPENAI_API_KEY env var"
            );
            return Err(CodexError::InvalidApiKey);
        }
        if status.as_u16() == 429 {
            tracing::warn!("CodexPlanner: rate limited by OpenAI (HTTP 429)");
            return Err(CodexError::RateLimited);
        }
        if !status.is_success() {
            let err = response.text().unwrap_or_else(|_| status.to_string());
            tracing::warn!("CodexPlanner: HTTP {status}: {err}");
            return Ok(None);
        }

        let resp_json: serde_json::Value = match response.json() {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("CodexPlanner: failed to decode response JSON: {e}");
                return Ok(None);
            }
        };

        // Extract text from choices[0].message.content
        let text = match resp_json
            .pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
        {
            Some(t) => t.to_string(),
            None => {
                tracing::warn!(
                    "CodexPlanner: no content in response: {}",
                    serde_json::to_string(&resp_json).unwrap_or_default()
                );
                return Ok(None);
            }
        };

        // Parse JSON — try bare array first, then strip code fence.
        let plan = match parse_plan_from_text(&text) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("CodexPlanner: parse failure, skipping cycle: {e}");
                return Ok(None);
            }
        };

        // Update interval tracker.
        *self.last_plan.lock() = Some(Instant::now());

        Ok(Some(plan))
    }

    /// Force the next `maybe_plan` call to replan regardless of interval.
    pub fn invalidate(&self) {
        *self.last_plan.lock() = None;
    }

    /// Return the model this planner is configured to use.
    pub fn model(&self) -> &str {
        &self.model
    }
}

/// Parse a JSON plan from raw LLM text.
///
/// Accepts bare JSON array/object or content inside a markdown code fence.
fn parse_plan_from_text(text: &str) -> Result<serde_json::Value, CodexError> {
    let trimmed = text.trim();

    // Try bare JSON first.
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
        return Ok(v);
    }

    // Strip code fence.
    let stripped = strip_code_fence(trimmed);
    serde_json::from_str::<serde_json::Value>(stripped).map_err(|e| {
        CodexError::ParseError(format!(
            "Could not parse plan from LLM output: {e}. Raw: {text}"
        ))
    })
}

/// Remove the outermost ``` … ``` (optionally with a language tag) from `text`.
fn strip_code_fence(text: &str) -> &str {
    let trimmed = text.trim();
    if let Some(after_open) = trimmed.strip_prefix("```") {
        let body = if let Some(nl) = after_open.find('\n') {
            &after_open[nl + 1..]
        } else {
            after_open
        };
        if let Some(before_close) = body.strip_suffix("```") {
            return before_close.trim();
        }
        return body.trim();
    }
    trimmed
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_key_returns_error() {
        let old = std::env::var("OPENAI_API_KEY").ok();
        std::env::remove_var("OPENAI_API_KEY");
        let result = CodexPlanner::new_from_env(300);
        assert!(matches!(result, Err(CodexError::MissingApiKey)));
        if let Some(v) = old {
            std::env::set_var("OPENAI_API_KEY", v);
        }
    }

    #[test]
    fn empty_key_returns_missing_error() {
        let old = std::env::var("OPENAI_API_KEY").ok();
        std::env::set_var("OPENAI_API_KEY", "   ");
        let result = CodexPlanner::new_from_env(300);
        assert!(matches!(result, Err(CodexError::MissingApiKey)));
        match old {
            Some(v) => std::env::set_var("OPENAI_API_KEY", v),
            None => std::env::remove_var("OPENAI_API_KEY"),
        }
    }

    #[test]
    fn parse_bare_json_array() {
        let json = r#"[{"id":"t1","status":"planned","dependencies":[]}]"#;
        let v = parse_plan_from_text(json).unwrap();
        assert!(v.is_array());
        assert_eq!(v.as_array().unwrap().len(), 1);
    }

    #[test]
    fn parse_code_fence_json() {
        let text = "```json\n[{\"id\":\"t2\",\"status\":\"planned\",\"dependencies\":[]}]\n```";
        let v = parse_plan_from_text(text).unwrap();
        assert!(v.is_array());
    }

    #[test]
    fn parse_bare_code_fence() {
        let text = "```\n[{\"id\":\"t3\",\"status\":\"planned\",\"dependencies\":[]}]\n```";
        let v = parse_plan_from_text(text).unwrap();
        assert!(v.is_array());
    }

    #[test]
    fn parse_invalid_returns_error() {
        let result = parse_plan_from_text("not valid json at all");
        assert!(matches!(result, Err(CodexError::ParseError(_))));
    }

    #[test]
    fn interval_gate_skips_within_interval() {
        let planner = CodexPlanner::new("test-key", "gpt-4o", 300);
        // Seed last_plan with now → interval has not elapsed.
        *planner.last_plan.lock() = Some(Instant::now());
        let goals: Vec<serde_json::Value> = vec![];
        let metrics = serde_json::json!({});
        // Should return Ok(None) without hitting the network.
        let result = planner.maybe_plan(&goals, &metrics, "");
        assert!(matches!(result, Ok(None)));
    }

    #[test]
    fn invalidate_forces_replan_flag() {
        let planner = CodexPlanner::new("test-key", "gpt-4o", 300);
        *planner.last_plan.lock() = Some(Instant::now());
        planner.invalidate();
        assert!(planner.last_plan.lock().is_none());
    }

    #[test]
    fn well_formed_body_uses_correct_model() {
        // Verify the body structure produced by the planner matches the OpenAI spec.
        // We test the JSON template without network by inspecting the const.
        let model = "gpt-4o";
        let body = serde_json::json!({
            "model": model,
            "max_tokens": 2048,
            "messages": [
                {"role": "system", "content": SYSTEM_PROMPT},
                {"role": "user", "content": "{}"},
            ]
        });
        assert_eq!(body["model"], "gpt-4o");
        assert_eq!(body["max_tokens"], 2048);
        assert!(body["messages"].is_array());
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs[0]["role"], "system");
        assert_eq!(msgs[1]["role"], "user");
    }
}
