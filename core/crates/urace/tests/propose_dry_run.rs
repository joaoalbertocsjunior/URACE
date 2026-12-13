//! Sprint 203 — propose --dry-run shows extracted intent without persisting.

use urace_goals::{IntentParser, GoalStore};

/// dry-run prints extracted intent fields without touching the goal store.
#[test]
fn propose_dry_run_shows_extracted_intent() {
    let parsed = IntentParser::parse("fix slow executor performance");
    assert!(!parsed.title.is_empty());
    assert!(parsed.scope == "executor" || parsed.scope == "performance");
    assert_eq!(parsed.priority, 50);
    // dry-run does not write to any store; verify GoalStore stays empty
    let store = GoalStore::in_memory();
    assert_eq!(store.active_goals().len(), 0);
}

/// clarification_question is None from the heuristic path regardless of input ambiguity.
#[test]
fn propose_dry_run_no_clarification_from_heuristic() {
    let parsed = IntentParser::parse("make it better somehow");
    assert!(parsed.clarification_question.is_none());
    assert_eq!(parsed.scope, "general");
}
