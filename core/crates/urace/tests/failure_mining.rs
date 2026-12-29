//! Sprint 179 — failure-pattern mining tests.
//!
//! Verifies that FailurePatternDetector escalates to a debug goal after N
//! consecutive failures and that AutoGoalEngine inserts it into GoalStore.

use urace_goals::{AutoGoalEngine, FailurePatternDetector, GoalStatus, GoalStore};

/// Three consecutive failures on "executor" scope → debug goal in GoalStore.
#[test]
fn consecutive_failures_create_debug_goal() {
    let detector = FailurePatternDetector::new(); // threshold = 3
    let store = GoalStore::in_memory();
    let engine = AutoGoalEngine::new();

    // First two failures — below threshold, no suggestion yet.
    assert!(detector.record_failure("executor").is_none());
    assert!(detector.record_failure("executor").is_none());
    assert!(store.goals_by_status(GoalStatus::Pending).is_empty());

    // Third failure — threshold reached; suggestion returned.
    let suggestion = detector.record_failure("executor");
    assert!(
        suggestion.is_some(),
        "third failure must return a suggestion"
    );

    let s = suggestion.unwrap();
    assert!(
        s.title.contains("executor"),
        "suggestion title should name the scope: got {}",
        s.title
    );

    engine.suggest_from_outcomes(&[s], &store);

    let pending = store.goals_by_status(GoalStatus::Pending);
    assert!(!pending.is_empty(), "debug goal must be in GoalStore");

    let found = pending
        .iter()
        .any(|g| g.title.contains("Investigate") && g.title.contains("executor"));
    assert!(found, "debug goal title must match expected pattern");
}

/// Success between failures resets the counter.
#[test]
fn success_breaks_failure_streak() {
    let detector = FailurePatternDetector::new();
    let store = GoalStore::in_memory();

    detector.record_failure("memory");
    detector.record_failure("memory");
    detector.record_success("memory"); // reset
                                       // Now need 3 more to escalate
    assert!(detector.record_failure("memory").is_none());
    assert!(detector.record_failure("memory").is_none());
    // Still no escalation after only 2 post-reset failures
    assert!(store.goals_by_status(GoalStatus::Pending).is_empty());
}

/// Custom threshold respected.
#[test]
fn custom_threshold_works() {
    let detector = FailurePatternDetector::with_threshold(2);
    // First failure — below threshold.
    assert!(detector.record_failure("cost").is_none());
    // Second failure — threshold reached.
    let s = detector.record_failure("cost");
    assert!(s.is_some());
    assert!(s.unwrap().title.contains("cost"));
}

/// Count resets after escalation so the same scope doesn't fire twice in a row.
#[test]
fn no_duplicate_escalation() {
    let detector = FailurePatternDetector::new();
    for _ in 0..3 {
        detector.record_failure("security");
    }
    // Count reset; next 2 must not escalate.
    assert!(detector.record_failure("security").is_none());
    assert!(detector.record_failure("security").is_none());
}
