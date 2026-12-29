//! Sprint 176 — freeform propose integration test.
//!
//! Verifies that IntentParser correctly extracts scope and that a proposed goal
//! is inserted into GoalStore without requiring a live daemon.

use urace_goals::{current_unix_secs, Goal, GoalStatus, GoalStore, IntentParser};

/// IntentParser extracts scope and title from "reduce memory usage in executor".
/// GoalStore accepts the resulting goal and returns it on retrieval.
#[test]
fn propose_freeform_creates_goal() {
    let parsed = IntentParser::parse("reduce memory usage in executor");
    assert!(!parsed.title.is_empty(), "title must be non-empty");
    // "executor" or "memory" are both valid — either keyword can dominate.
    assert!(
        parsed.scope == "executor" || parsed.scope == "memory",
        "expected scope executor or memory, got {}",
        parsed.scope
    );

    let goal_id = format!("test-prop-{}", current_unix_secs());
    let goal = Goal {
        goal_id: goal_id.clone(),
        title: parsed.title.clone(),
        scope: parsed.scope.clone(),
        status: GoalStatus::Pending,
        created_at: format!("epoch-{}", current_unix_secs()),
        completed_at: None,
        score_delta: None,
        updated_at_secs: current_unix_secs(),
        pass_count: 0,
        priority: 0,
        ..Default::default()
    };

    let store = GoalStore::in_memory();
    store.create(goal).expect("goal store create must succeed");

    let pending = store.goals_by_status(GoalStatus::Pending);
    let retrieved = pending
        .iter()
        .find(|g| g.goal_id == goal_id)
        .expect("goal must be retrievable after create");
    assert_eq!(retrieved.scope, parsed.scope);
    assert_eq!(retrieved.status, GoalStatus::Pending);
}

/// Urgency keywords elevate priority to 80.
#[test]
fn propose_urgency_sets_high_priority() {
    let parsed = IntentParser::parse("critical: fix blocking executor crash");
    assert_eq!(parsed.priority, 80);
    assert!(parsed.scope == "executor" || parsed.scope == "general");
}

/// Unknown scope falls back to "general".
#[test]
fn propose_unknown_scope_defaults_to_general() {
    let parsed = IntentParser::parse("make everything more synergistic");
    assert_eq!(parsed.scope, "general");
    assert_eq!(parsed.priority, 50);
}

/// "and" connector splits into two subtasks with correct capability mapping.
#[test]
fn propose_decomposition_splits_subtasks() {
    let parsed =
        IntentParser::parse("reduce memory usage in executor and improve coverage in testing");
    assert_eq!(
        parsed.subtasks.len(),
        2,
        "expected 2 subtasks from 'and' split"
    );

    let first = &parsed.subtasks[0];
    assert!(
        first.capability == "executor" || first.capability == "memory",
        "first subtask capability should be executor or memory, got {}",
        first.capability
    );

    let second = &parsed.subtasks[1];
    assert!(
        second.capability == "coverage" || second.capability == "testing",
        "second subtask capability should be coverage or testing, got {}",
        second.capability
    );
}

/// SLA encoding from free text.
#[test]
fn propose_subtask_sla_encoded() {
    use urace_goals::SubtaskSpec;
    let parsed = IntentParser::parse("fix performance within 500ms and reduce cost");
    assert_eq!(parsed.subtasks.len(), 2);
    assert_eq!(parsed.subtasks[0].sla_ms, Some(500));
    // The SubtaskSpec type is accessible
    let _: &SubtaskSpec = &parsed.subtasks[1];
}
