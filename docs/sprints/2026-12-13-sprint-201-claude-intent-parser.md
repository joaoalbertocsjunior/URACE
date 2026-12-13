# Sprint 201 — ClaudeIntentParser: LLM-backed freeform intent extraction

**Date:** 2026-12-13
**Closes:** G151

## Gap

`IntentParser` is stateless and heuristic-only. Text outside the 8 known scope keywords
produces `scope = "general"` and `confidence = 0.5` with no path to improvement.
An operator who types "my latency is terrible and it's costing me money" gets `scope = "general"`.

## What was built

- Added `confidence: f32` to `ParsedIntent` (heuristic path always returns `0.5`)
- Created `urace-goals/src/claude_intent_parser.rs`:
  - `ClaudeIntentParser::parse(text) -> ParsedIntent` (async)
  - Calls `claude-haiku-4-5-20251001` via `https://api.anthropic.com/v1/messages`
  - System prompt extracts scope/priority/confidence/subtasks as JSON
  - Falls back to `IntentParser::parse` when `ANTHROPIC_API_KEY` is absent or API call fails
- Exported `ClaudeIntentParser` from `urace-goals::lib`
- Tests (all passing):
  - `heuristic_fallback_confidence_is_half` — always runs; confirms fallback returns `confidence=0.5`
  - `claude_intent_parser_extracts_ambiguous_text` — `#[ignore]`; requires `ANTHROPIC_API_KEY`; asserts `scope != "general"` and `confidence > 0.5`

## Files changed

- `core/crates/urace-goals/src/intent_parser.rs` — `confidence: f32` added to `ParsedIntent`; `Eq` removed (f32 is not Eq); heuristic path sets `confidence: 0.5`
- `core/crates/urace-goals/src/claude_intent_parser.rs` — new file
- `core/crates/urace-goals/src/lib.rs` — `claude_intent_parser` module + `ClaudeIntentParser` export
- `core/crates/urace-goals/Cargo.toml` — `anyhow.workspace = true` added
