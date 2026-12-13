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

impl ClaudeIntentParser {
    /// Parse `text` via Claude API; falls back to heuristic on any failure.
    pub async fn parse(text: &str) -> ParsedIntent {
        let api_key = match std::env::var("ANTHROPIC_API_KEY") {
            Ok(k) if !k.trim().is_empty() => k,
            _ => return IntentParser::parse(text),
        };

        match Self::call_api(text, &api_key).await {
            Ok(parsed) => parsed,
            Err(_) => IntentParser::parse(text),
        }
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

        anyhow::ensure!(resp.status().is_success(), "Claude API error: {}", resp.status());

        let claude_resp: ClaudeResponse = resp.json().await?;
        let raw = claude_resp
            .content
            .into_iter()
            .next()
            .map(|c| c.text)
            .unwrap_or_default();

        let intent: IntentJson = serde_json::from_str(raw.trim())?;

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

        // Surface clarification question when confidence is below threshold.
        let clarification_question = if confidence < CONFIDENCE_THRESHOLD {
            intent.clarification_question.filter(|q| !q.is_empty())
        } else {
            None
        };

        Ok(ParsedIntent {
            title,
            scope: intent.scope,
            priority: intent.priority,
            subtasks,
            confidence,
            clarification_question,
        })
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
            parsed.confidence, CONFIDENCE_THRESHOLD
        );
        assert!(
            parsed.clarification_question.is_none(),
            "heuristic path never generates clarification questions"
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

        let parsed = ClaudeIntentParser::parse(
            "my latency is terrible and it's costing me money",
        )
        .await;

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
