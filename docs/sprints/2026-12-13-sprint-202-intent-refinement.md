# Sprint 202 — Multi-turn intent refinement + confidence threshold

**Date:** 2026-12-13  **Closes:** G152

Added `clarification_question: Option<String>` to `ParsedIntent`.
`CONFIDENCE_THRESHOLD = 0.7` in `claude_intent_parser.rs`.
When Claude confidence < threshold the `clarification_question` is surfaced.
Heuristic path always returns `None`.
Test `intent_requires_clarification_below_threshold` always runs.
