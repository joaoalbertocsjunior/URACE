//! Cycle 30 — Sprints 237-240: Autonomous Product Intelligence tests.
use std::collections::HashMap;
use urace_goals::{
    AcceptedStateFeedback, AutoGoalEngine, Goal, GoalStatus, GoalStore, ProductSignal,
    ProductStateInspector, ProductStateSnapshot, SignalIngester,
};

fn open_store(dir: &tempfile::TempDir) -> GoalStore {
    GoalStore::open(dir.path().join("goals.jsonl"), [0u8; 32]).unwrap()
}

fn make_pending_goal(id: &str, scope: &str, kpi_target: Option<f64>) -> Goal {
    Goal {
        goal_id: id.to_string(),
        title: format!("goal {id}"),
        scope: scope.to_string(),
        status: GoalStatus::Pending,
        created_at: "0".to_string(),
        kpi_target,
        ..Default::default()
    }
}

// ── Sprint 237: ProductStateInspector ────────────────────────────────────────

#[test]
fn inspect_empty_store_returns_zeros() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    let snap =
        ProductStateInspector::inspect(&store, HashMap::new(), &dir.path().join("roi.jsonl"));
    assert_eq!(snap.active_goals, 0);
    assert_eq!(snap.completed_goals, 0);
    assert_eq!(snap.total_roi, None);
    assert_eq!(snap.contribution_count, 0);
}

#[test]
fn inspect_counts_pending_and_completed() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    store.create(make_pending_goal("g1", "test", None)).unwrap();
    store.create(make_pending_goal("g2", "test", None)).unwrap();
    store.complete("g1", 1).unwrap();

    let snap =
        ProductStateInspector::inspect(&store, HashMap::new(), &dir.path().join("roi.jsonl"));
    assert_eq!(snap.active_goals, 1);
    assert_eq!(snap.completed_goals, 1);
}

#[test]
fn inspect_surfaces_kpi_metrics() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    let metrics: HashMap<String, f64> = [("test_pass_rate".to_string(), 0.9)].into();
    let snap = ProductStateInspector::inspect(&store, metrics, &dir.path().join("roi.jsonl"));
    assert_eq!(snap.kpi_metrics.get("test_pass_rate"), Some(&0.9));
}

// ── Sprint 238: SignalIngester ─────────────────────────────────────────────────

#[test]
fn signal_ingester_updates_matching_goal() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    store
        .create(make_pending_goal("g1", "test_pass_rate", Some(0.95)))
        .unwrap();

    let signal = ProductSignal::new("test_pass_rate", 0.95, "ci");
    let updated = SignalIngester::ingest(&signal, &store);
    assert_eq!(updated, 1);

    // Goal should be auto-completed since value reached target.
    let g = store.get("g1").unwrap();
    assert_eq!(g.status, GoalStatus::Completed);
}

#[test]
fn signal_ingester_ignores_unrelated_goals() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    store
        .create(make_pending_goal("g1", "latency_ms", Some(50.0)))
        .unwrap();

    let signal = ProductSignal::new("test_pass_rate", 0.95, "ci");
    let updated = SignalIngester::ingest(&signal, &store);
    assert_eq!(updated, 0);
}

#[test]
fn signal_ingester_skips_goals_without_kpi_target() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    store
        .create(make_pending_goal("g1", "test_pass_rate", None))
        .unwrap();

    let signal = ProductSignal::new("test_pass_rate", 0.95, "ci");
    let updated = SignalIngester::ingest(&signal, &store);
    assert_eq!(updated, 0);
}

// ── Sprint 239: AcceptedStateFeedback ────────────────────────────────────────

#[test]
fn feedback_no_change_creates_no_goals() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    let engine = AutoGoalEngine::new();

    let snap = ProductStateSnapshot {
        active_goals: 2,
        completed_goals: 1,
        contribution_count: 5,
        ..Default::default()
    };
    // No change — same before and after.
    let created = AcceptedStateFeedback::generate_followup_goals(&snap, &snap, &engine, &store);
    assert_eq!(created, 0);
}

#[test]
fn feedback_on_contribution_without_completion_creates_debug_goal() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    let engine = AutoGoalEngine::new();

    let before = ProductStateSnapshot {
        active_goals: 1,
        completed_goals: 1,
        contribution_count: 5,
        ..Default::default()
    };
    let after = ProductStateSnapshot {
        active_goals: 1,
        completed_goals: 1,    // no new completions
        contribution_count: 6, // but new contribution
        ..Default::default()
    };
    let created = AcceptedStateFeedback::generate_followup_goals(&before, &after, &engine, &store);
    assert!(created >= 1);
}

#[test]
fn feedback_on_kpi_regression_creates_repair_goal() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(&dir);
    let engine = AutoGoalEngine::new();

    let before = ProductStateSnapshot {
        kpi_metrics: [("coverage".to_string(), 85.0)].into(),
        ..Default::default()
    };
    let after = ProductStateSnapshot {
        kpi_metrics: [("coverage".to_string(), 70.0)].into(), // regression
        ..Default::default()
    };
    let created = AcceptedStateFeedback::generate_followup_goals(&before, &after, &engine, &store);
    assert!(created >= 1);
}

// ── Sprint 240: urace inspect CLI ────────────────────────────────────────────

#[test]
fn inspect_cli_no_panic_on_empty_root() {
    use urace::cli_metrics::handle_inspect;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("state")).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(handle_inspect(dir.path(), false)).unwrap();
}

#[test]
fn inspect_cli_json_mode() {
    use urace::cli_metrics::handle_inspect;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("state")).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(handle_inspect(dir.path(), true)).unwrap();
}
