//! Sprint 178 — outcome-to-goal synthesis tests.
//!
//! Verifies OutcomeMiner extracts hints from executor output and that
//! AutoGoalEngine::suggest_from_outcomes inserts them into GoalStore.

use urace_goals::{AutoGoalEngine, GoalStatus, GoalStore, OutcomeMiner};

/// Injecting output with "consider" hint → goal created in GoalStore.
#[test]
fn outcome_hint_creates_goal() {
    let output = "consider reducing cache TTL to improve latency";
    let hints = OutcomeMiner::mine(output);
    assert!(
        !hints.is_empty(),
        "OutcomeMiner must find at least one hint"
    );
    assert!(
        hints[0].title.to_lowercase().contains("consider"),
        "hint title should contain the trigger phrase"
    );

    let store = GoalStore::in_memory();
    AutoGoalEngine::new().suggest_from_outcomes(&hints, &store);

    let pending = store.goals_by_status(GoalStatus::Pending);
    assert!(
        !pending.is_empty(),
        "suggest_from_outcomes must insert at least one goal"
    );
    let found = pending
        .iter()
        .any(|g| g.title.to_lowercase().contains("consider") && g.goal_id.starts_with("outcome-"));
    assert!(
        found,
        "goal title should contain hint text and have outcome- prefix"
    );
}

/// Multiple distinct hints produce multiple goals.
#[test]
fn multiple_hints_create_multiple_goals() {
    let output =
        "consider reducing cache TTL\nTODO: fix memory leak in executor\nbottleneck in scheduler";
    let hints = OutcomeMiner::mine(output);
    assert!(
        hints.len() >= 2,
        "expected at least 2 hints, got {}",
        hints.len()
    );

    let store = GoalStore::in_memory();
    AutoGoalEngine::new().suggest_from_outcomes(&hints, &store);

    let pending = store.goals_by_status(GoalStatus::Pending);
    assert!(pending.len() >= 2, "expected at least 2 goals created");
}

/// Clean output produces no goals.
#[test]
fn clean_output_produces_no_goals() {
    let output = "Build succeeded. All tests passed.";
    let hints = OutcomeMiner::mine(output);
    assert!(hints.is_empty());

    let store = GoalStore::in_memory();
    AutoGoalEngine::new().suggest_from_outcomes(&hints, &store);

    assert!(store.goals_by_status(GoalStatus::Pending).is_empty());
}
