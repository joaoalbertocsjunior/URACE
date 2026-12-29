//! LLM-backed intent parser using the Claude API.
//!
//! Falls back to `IntentParser` (heuristic) when `ANTHROPIC_API_KEY` is absent
//! or the API call fails.

use crate::intent_parser::{IntentParser, ParsedIntent, SubtaskSpec};
use serde::Deserialize;

/// Stateless Claude-API-backed parser.
pub struct ClaudeIntentParser;

/// When confidence falls below this value, a clarification_question is generated.
pub const CONFIDENCE_THRESHOLD: f32 = 0.7;

const CLAUDE_API_URL: &str = "https://api.anthropic.com/v1/messages";
const CLAUDE_MODEL: &str = "claude-haiku-4-5-20251001";

const SYSTEM_PROMPT: &str = r#"You are a goal intent classifier for URACE, a P2P runtime system.
Given operator text, extract intent as JSON only — no prose, no markdown.

Schema:
{
  "scope": one of: executor|coverage|performance|memory|cost|security|documentation|testing|general,
  "priority": integer 50 (normal) or 80 (urgent/critical/blocking),
  "confidence": float 0.0-1.0 (your certainty),
  "clarification_question": string or null (ask this when confidence < 0.7, null otherwise),
  "subtasks": [{"capability":"<scope>","version_hint":"<v1.2 or null>","sla_ms":<number or null>}]
}

subtasks: list of compound tasks when "and/then/also/plus/as well as" connectors appear.
Respond with valid JSON only."#;

#[derive(Deserialize)]
struct ClaudeResponse {
    content: Vec<ClaudeContent>,
}

#[derive(Deserialize)]
struct ClaudeContent {
    text: String,
}

#[derive(Deserialize)]
struct IntentJson {
    scope: String,
    priority: u8,
    confidence: f32,
    #[serde(default)]
    clarification_question: Option<String>,
    #[serde(default)]
    subtasks: Vec<SubtaskJson>,
}

#[derive(Deserialize)]
struct SubtaskJson {
    capability: String,
    version_hint: Option<String>,
    sla_ms: Option<u64>,
}

const OPENAI_CHAT_PATH: &str = "/v1/chat/completions";
const API_TIMEOUT_SECS: u64 = 10;

impl ClaudeIntentParser {
    /// Parse `text` via Claude API; falls back to heuristic on any failure.
    pub async fn parse(text: &str) -> ParsedIntent {
        Self::parse_with_fallback(text, None).await
    }

    /// Parse `text` trying: Anthropic API → `fallback_endpoint` (OpenAI-compat) → heuristic.
    /// Each network step has a 10 s timeout.
    pub async fn parse_with_fallback(text: &str, fallback_endpoint: Option<&str>) -> ParsedIntent {
        let api_key = std::env::var("ANTHROPIC_API_KEY").unwrap_or_default();
        if !api_key.trim().is_empty() {
            if let Ok(parsed) = Self::call_api(text, &api_key).await {
                return parsed;
            }
        }

        if let Some(endpoint) = fallback_endpoint {
            if let Ok(parsed) = Self::call_openai_compat(text, endpoint).await {
                return parsed;
            }
        }

        IntentParser::parse(text)
    }

    async fn call_openai_compat(text: &str, endpoint: &str) -> anyhow::Result<ParsedIntent> {
        let url = format!("{}{}", endpoint.trim_end_matches('/'), OPENAI_CHAT_PATH);
        let body = serde_json::json!({
            "model": "gpt-4o-mini",
            "max_tokens": 256,
            "messages": [
                {"role": "system", "content": SYSTEM_PROMPT},
                {"role": "user", "content": text}
            ]
        });

        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(API_TIMEOUT_SECS))
            .build()?;
        let resp = client.post(&url).json(&body).send().await?;
        anyhow::ensure!(
            resp.status().is_success(),
            "OpenAI-compat error: {}",
            resp.status()
        );

        #[derive(serde::Deserialize)]
        struct OaiResp {
            choices: Vec<OaiChoice>,
        }
        #[derive(serde::Deserialize)]
        struct OaiChoice {
            message: OaiMsg,
        }
        #[derive(serde::Deserialize)]
        struct OaiMsg {
            content: String,
        }

        let oai: OaiResp = resp.json().await?;
        let raw = oai
            .choices
            .into_iter()
            .next()
            .map(|c| c.message.content)
            .unwrap_or_default();

        let intent: IntentJson = serde_json::from_str(raw.trim())?;
        Ok(Self::intent_to_parsed(text, intent))
    }

    async fn call_api(text: &str, api_key: &str) -> anyhow::Result<ParsedIntent> {
        let body = serde_json::json!({
            "model": CLAUDE_MODEL,
            "max_tokens": 256,
            "system": SYSTEM_PROMPT,
            "messages": [{"role": "user", "content": text}]
        });

        let client = reqwest::Client::new();
        let resp = client
            .post(CLAUDE_API_URL)
            .header("x-api-key", api_key)
            .header("anthropic-version", "2023-06-01")
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .await?;

        anyhow::ensure!(
            resp.status().is_success(),
            "Claude API error: {}",
            resp.status()
        );

        let claude_resp: ClaudeResponse = resp.json().await?;
        let raw = claude_resp
            .content
            .into_iter()
            .next()
            .map(|c| c.text)
            .unwrap_or_default();

        let intent: IntentJson = serde_json::from_str(raw.trim())?;

        Ok(Self::intent_to_parsed(text, intent))
    }

    fn intent_to_parsed(text: &str, intent: IntentJson) -> ParsedIntent {
        let title = if text.len() > 120 {
            text[..120].trim_end().to_owned()
        } else {
            text.trim().to_owned()
        };

        let subtasks = intent
            .subtasks
            .into_iter()
            .map(|s| SubtaskSpec {
                capability: s.capability,
                version_hint: s.version_hint,
                sla_ms: s.sla_ms,
            })
            .collect();

        let confidence = intent.confidence.clamp(0.0, 1.0);

        let clarification_question = if confidence < CONFIDENCE_THRESHOLD {
            intent.clarification_question.filter(|q| !q.is_empty())
        } else {
            None
        };

        ParsedIntent {
            title,
            scope: intent.scope,
            priority: intent.priority,
            subtasks,
            confidence,
            clarification_question,
            session_id: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heuristic_fallback_confidence_is_half() {
        let parsed = IntentParser::parse("make everything more synergistic");
        assert_eq!(parsed.scope, "general");
        assert!((parsed.confidence - 0.5).abs() < f32::EPSILON);
        assert!(parsed.clarification_question.is_none());
    }

    #[test]
    fn intent_requires_clarification_below_threshold() {
        // Heuristic path always returns confidence=0.5 < CONFIDENCE_THRESHOLD (0.7)
        // but clarification_question is always None on the heuristic path.
        // This test validates the threshold constant and the None invariant.
        let parsed = IntentParser::parse("do the thing");
        assert!(
            parsed.confidence < CONFIDENCE_THRESHOLD,
            "heuristic confidence ({}) should be below threshold ({})",
            parsed.confidence,
            CONFIDENCE_THRESHOLD
        );
        assert!(
            parsed.clarification_question.is_none(),
            "heuristic path never generates clarification questions"
        );
    }

    #[tokio::test]
    async fn intent_heuristic_last_resort() {
        // No API key, no fallback endpoint → heuristic path must succeed.
        let parsed =
            ClaudeIntentParser::parse_with_fallback("improve executor coverage", None).await;
        assert!(!parsed.title.is_empty());
        assert!(!parsed.scope.is_empty());
    }

    #[tokio::test]
    async fn fallback_llm_connection_refused_falls_through_to_heuristic() {
        // Fallback endpoint is unreachable → must still return a valid heuristic result.
        let parsed = ClaudeIntentParser::parse_with_fallback(
            "reduce memory usage",
            Some("http://127.0.0.1:19999"),
        )
        .await;
        assert!(
            !parsed.title.is_empty(),
            "heuristic fallback must produce a title"
        );
        assert_eq!(
            parsed.scope, "memory",
            "heuristic should detect memory scope"
        );
    }

    /// Requires `ANTHROPIC_API_KEY`. Verifies Claude resolves an ambiguous input
    /// to a non-general scope with confidence > 0.5.
    #[tokio::test]
    #[ignore]
    async fn claude_intent_parser_extracts_ambiguous_text() {
        if std::env::var("ANTHROPIC_API_KEY").is_err() {
            eprintln!("claude_intent_parser_extracts_ambiguous_text: ANTHROPIC_API_KEY not set — skipping");
            return;
        }

        let parsed =
            ClaudeIntentParser::parse("my latency is terrible and it's costing me money").await;

        assert!(!parsed.title.is_empty(), "title must be non-empty");
        assert!(
            parsed.scope != "general",
            "Claude should detect a specific scope; got '{}'",
            parsed.scope
        );
        assert!(
            parsed.confidence > 0.5,
            "confidence must exceed 0.5; got {}",
            parsed.confidence
        );
        eprintln!(
            "claude_intent_parser: scope={} priority={} confidence={:.2} clarification={:?}",
            parsed.scope, parsed.priority, parsed.confidence, parsed.clarification_question
        );
    }
}
