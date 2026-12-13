# Sprint 176 — Wire urace propose

**Date:** 2026-12-12
**Status:** ✅ Done

## Goal

`urace propose "<free text>"` creates a §62z-gated goal from natural language. Wire the stubbed `propose` command in `urace/src/cli_work.rs` to a new `IntentParser` in `urace-goals/src/intent_parser.rs` that extracts title, scope, and priority from freeform text using a simple keyword/regex heuristic (no LLM dependency). The goal is §62z-checked before insertion into GoalStore, so a denied authority decision blocks goal creation rather than silently inserting it.

## Background

- `urace/src/cli_work.rs` — `propose` arm currently a stub; prints "not yet wired"
- `urace-goals/src/` — `GoalStore` and `AutoGoalEngine` exist; no intent parsing layer
- `urace-authority/src/authority.rs` — §62z gate with `classify_operation()` and scope routing
- `urace/tests/` — propose-related test file absent

## Changes required

### New file: `urace-goals/src/intent_parser.rs`

`IntentParser` struct with a single method `parse(text: &str) -> ParsedIntent`. `ParsedIntent` carries:
- `title: String` — extracted from input (trimmed, max 120 chars)
- `scope: String` — keyword match against known scopes (`"executor"`, `"coverage"`, `"performance"`, `"memory"`, `"cost"`, `"security"`, `"documentation"`, `"testing"`); defaults to `"general"` if none match
- `priority: u8` — elevated to 80 if text contains urgency keywords (`"urgent"`, `"critical"`, `"block"`, `"immediately"`); default 50

### `urace/src/cli_work.rs`

Wire the `propose` match arm:
1. Call `IntentParser::parse(&text)` to get `ParsedIntent`
2. Build a `§62z` authority check with scope `"implementation"` and operation type `GoalCreation`
3. On `AutonomouslyAuthorized` → insert into `GoalStore`; print goal ID and extracted scope
4. On `Denied` or `RequiresAuthoritativeDecision` → print authority decision and exit non-zero

### `urace/tests/propose_intent.rs`

New test file. Test `propose_freeform_creates_goal`: call `IntentParser::parse("reduce memory usage in executor")` → assert scope is `"executor"` or `"memory"`, assert title non-empty → create goal via `GoalStore` and assert it appears on retrieval.

## Acceptance criteria

```sh
cargo test -p urace --test propose_intent -- propose_freeform_creates_goal
```

## What this closes

G126 — `urace propose` is a stub; there is no natural-language-to-goal path, so operators cannot express intent without knowing GoalStore internals.

## Dependencies

None
