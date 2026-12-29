//! Sprint 180 — cross-cycle goal learning tests.
//!
//! Verifies GoalLearner builds scope weights from mint outcomes and that
//! apply_to_goals produces higher adjusted priority for minting scopes.

use urace_goals::{current_unix_secs, Goal, GoalLearner, GoalStatus, GoalStore};

fn pending_goal(id: &str, scope: &str) -> Goal {
    Goal {
        goal_id: id.to_owned(),
        title: format!("Goal {id}"),
        scope: scope.to_owned(),
        status: GoalStatus::Pending,
        created_at: format!("epoch-{}", current_unix_secs()),
        completed_at: None,
        score_delta: None,
        updated_at_secs: current_unix_secs(),
        pass_count: 0,
        priority: 0,
        ..Default::default()
    }
}

/// 5 coverage goals with positive score_delta → coverage weight increases →
/// coverage pending goal gets higher adjusted priority than general goal.
#[test]
fn mint_signal_reprioritizes_goals() {
    let store = GoalStore::in_memory();
    let hmac_key = [1u8; 32];

    // Write 5 coverage goals and complete them with positive score_delta.
    for i in 0..5u32 {
        let goal = pending_goal(&format!("cov-{i}"), "coverage");
        store.create(goal).unwrap();
        store.mark_active(&format!("cov-{i}")).unwrap();
        store.complete(&format!("cov-{i}"), 10).unwrap(); // score_delta > 0 → mint
    }

    let mut learner = GoalLearner::new();
    learner.learn_from_store(&store, 20);

    let coverage_weight = learner.weight_for("coverage");
    let general_weight = learner.weight_for("general");
    assert!(
        coverage_weight > general_weight,
        "coverage weight {coverage_weight} should exceed general weight {general_weight} after 5 mints"
    );

    // apply_to_goals reflects the weight difference.
    let goals = vec![
        pending_goal("pending-cov", "coverage"),
        pending_goal("pending-gen", "general"),
    ];
    let priorities = learner.apply_to_goals(&goals);
    assert_eq!(priorities.len(), 2);

    let cov_pri = priorities
        .iter()
        .find(|(id, _)| id == "pending-cov")
        .map(|(_, p)| *p)
        .unwrap();
    let gen_pri = priorities
        .iter()
        .find(|(id, _)| id == "pending-gen")
        .map(|(_, p)| *p)
        .unwrap();
    assert!(
        cov_pri > gen_pri,
        "coverage adjusted priority {cov_pri} should exceed general {gen_pri}"
    );
}

/// Persist + load round-trip preserves weights.
#[test]
fn persist_and_load_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("goal_weights.jsonl");

    let mut learner = GoalLearner::new();
    // Manually bump a weight.
    let store = GoalStore::in_memory();
    let goal = pending_goal("g1", "security");
    store.create(goal).unwrap();
    store.mark_active("g1").unwrap();
    store.complete("g1", 5).unwrap();
    learner.learn_from_store(&store, 10);

    learner.persist(&path).unwrap();

    let loaded = GoalLearner::load(&path);
    assert!(
        loaded.weight_for("security") > 1.0,
        "loaded learner should have boosted security weight"
    );
}

/// Goals with no mint history stay at base priority.
#[test]
fn unseen_scope_uses_base_priority() {
    let learner = GoalLearner::new();
    let goals = vec![pending_goal("g1", "mystery_scope")];
    let priorities = learner.apply_to_goals(&goals);
    assert_eq!(priorities[0].1, 50); // base priority unchanged
}
