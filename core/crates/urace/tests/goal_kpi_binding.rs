//! Cycle 29 — Sprint 234: Goal KPI binding and auto-completion.
use urace_goals::{Goal, GoalStatus, GoalStore};

fn make_store_with_goal(id: &str, baseline: f64, target: f64) -> GoalStore {
    let dir = tempfile::tempdir().unwrap();
    // Keep dir alive via a Box leak for the test scope; store uses tempdir path.
    let store = GoalStore::open(dir.path().join("goals.jsonl"), [0u8; 32]).unwrap();
    let g = Goal {
        goal_id: id.to_string(),
        title: format!("kpi goal {id}"),
        scope: "test".to_string(),
        status: GoalStatus::Pending,
        created_at: "0".to_string(),
        kpi_baseline: Some(baseline),
        kpi_current: Some(baseline),
        kpi_target: Some(target),
        ..Default::default()
    };
    store.create(g).unwrap();
    // Leak the tempdir so the files outlive the store in this test.
    std::mem::forget(dir);
    store
}

#[test]
fn goal_has_kpi_fields() {
    let dir = tempfile::tempdir().unwrap();
    let store = GoalStore::open(dir.path().join("goals.jsonl"), [0u8; 32]).unwrap();
    let g = Goal {
        goal_id: "g1".to_string(),
        title: "kpi goal g1".to_string(),
        scope: "test".to_string(),
        status: GoalStatus::Pending,
        created_at: "0".to_string(),
        kpi_baseline: Some(50.0),
        kpi_current: Some(50.0),
        kpi_target: Some(80.0),
        ..Default::default()
    };
    store.create(g).unwrap();
    let loaded = store.get("g1").unwrap();
    assert_eq!(loaded.kpi_baseline, Some(50.0));
    assert_eq!(loaded.kpi_current, Some(50.0));
    assert_eq!(loaded.kpi_target, Some(80.0));
}

#[test]
fn update_kpi_progress_below_target_stays_pending() {
    let store = make_store_with_goal("g2", 50.0, 80.0);
    let completed = store.update_kpi_progress("g2", 70.0).unwrap();
    assert!(!completed);
    let g = store.get("g2").unwrap();
    assert_eq!(g.status, GoalStatus::Pending);
    assert_eq!(g.kpi_current, Some(70.0));
}

#[test]
fn update_kpi_progress_at_target_completes_goal() {
    let store = make_store_with_goal("g3", 50.0, 80.0);
    let completed = store.update_kpi_progress("g3", 80.0).unwrap();
    assert!(completed);
    let g = store.get("g3").unwrap();
    assert_eq!(g.status, GoalStatus::Completed);
}

#[test]
fn update_kpi_progress_above_target_completes_goal() {
    let store = make_store_with_goal("g4", 50.0, 80.0);
    let completed = store.update_kpi_progress("g4", 95.0).unwrap();
    assert!(completed);
    let g = store.get("g4").unwrap();
    assert_eq!(g.status, GoalStatus::Completed);
}

#[test]
fn goal_without_kpi_target_not_auto_completed() {
    let dir = tempfile::tempdir().unwrap();
    let store = GoalStore::open(dir.path().join("goals.jsonl"), [0u8; 32]).unwrap();
    let g = Goal {
        goal_id: "g5".to_string(),
        title: "no kpi".to_string(),
        scope: "test".to_string(),
        status: GoalStatus::Pending,
        created_at: "0".to_string(),
        ..Default::default()
    };
    store.create(g).unwrap();
    let completed = store.update_kpi_progress("g5", 99.0).unwrap();
    assert!(!completed);
    let g = store.get("g5").unwrap();
    assert_eq!(g.status, GoalStatus::Pending);
}
