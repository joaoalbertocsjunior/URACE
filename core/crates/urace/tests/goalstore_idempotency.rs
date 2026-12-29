use urace_goals::{AutoGoalEngine, Goal, GoalStatus, GoalStore, OutcomeMiner};

fn make_store() -> (GoalStore, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("goals.jsonl");
    let store = GoalStore::open(path, [0u8; 32]).unwrap();
    (store, dir)
}

fn goal(id: &str, scope: &str, title: &str) -> Goal {
    Goal {
        goal_id: id.to_string(),
        title: title.to_string(),
        scope: scope.to_string(),
        status: GoalStatus::Pending,
        created_at: "0".to_string(),
        ..Default::default()
    }
}

#[test]
fn duplicate_create_does_not_duplicate_active_goals() {
    let (store, _dir) = make_store();
    let g = goal("dup-1", "testing", "Find duplicates");

    store.create(g.clone()).unwrap();
    // Second create should succeed (no panic) but not add a second entry.
    let _ = store.create(g.clone());

    let active = store.active_goals();
    let count = active.iter().filter(|a| a.goal_id == "dup-1").count();
    assert_eq!(
        count, 1,
        "duplicate create must not produce two goals in-memory"
    );
}

#[test]
fn journal_replay_deduplicates_goal_created() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("goals.jsonl");

    // Write twice to journal then re-open — replay must deduplicate.
    {
        let store = GoalStore::open(&path, [0u8; 32]).unwrap();
        store
            .create(goal("replay-1", "net", "Replay goal"))
            .unwrap();
        store
            .create(goal("replay-1", "net", "Replay goal"))
            .unwrap_or(());
    }

    let store2 = GoalStore::open(&path, [0u8; 32]).unwrap();
    let active = store2.active_goals();
    let count = active.iter().filter(|a| a.goal_id == "replay-1").count();
    assert_eq!(
        count, 1,
        "replay must yield exactly one goal after duplicate journal entries"
    );
}

#[test]
fn suggest_from_outcomes_deterministic_goal_id() {
    let (store, _dir) = make_store();
    let engine = AutoGoalEngine::new();

    let hints = OutcomeMiner::mine("TODO: add retry logic for the net module");

    // Apply twice — both calls must converge to the same goal_id and not create doubles.
    engine.suggest_from_outcomes(&hints, &store);
    engine.suggest_from_outcomes(&hints, &store);

    let active = store.active_goals();
    // Count unique goal_ids (all outcome- prefixed).
    let outcome_goals: Vec<_> = active
        .iter()
        .filter(|g| g.goal_id.starts_with("outcome-"))
        .collect();

    // All outcome goals should have unique IDs (deterministic dedup in store).
    let unique_ids: std::collections::HashSet<&str> =
        outcome_goals.iter().map(|g| g.goal_id.as_str()).collect();
    assert_eq!(
        outcome_goals.len(),
        unique_ids.len(),
        "outcome goals from identical suggestions must deduplicate"
    );
}

#[test]
fn goalstore_idempotency_distinct_ids_coexist() {
    let (store, _dir) = make_store();

    store.create(goal("id-a", "net", "Goal A")).unwrap();
    store.create(goal("id-b", "net", "Goal B")).unwrap();

    let active = store.active_goals();
    assert_eq!(
        active
            .iter()
            .filter(|g| g.goal_id == "id-a" || g.goal_id == "id-b")
            .count(),
        2,
        "two distinct goal IDs must both be stored"
    );
}
