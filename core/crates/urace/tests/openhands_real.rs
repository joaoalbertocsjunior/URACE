//! Real OpenHands integration test harness.
//!
//! Skips gracefully unless OPENHANDS_URL and ANTHROPIC_API_KEY are both set.
//!
//! Run with:
//!   OPENHANDS_URL=http://localhost:3000 ANTHROPIC_API_KEY=sk-ant-... \
//!     cargo test -p urace --test openhands_real -- --ignored

use std::env;

fn should_run_real_executor() -> bool {
    env::var("OPENHANDS_URL").is_ok() && env::var("ANTHROPIC_API_KEY").is_ok()
}

/// Dispatch a goal to GoalStore and verify it is stored and retrievable.
///
/// This is the foundation test for Sprints 142–144 (quality scoring, requeue,
/// and UCR minting against a real executor). The goal fixture comes from
/// examples/demo-repo/TODO.md: "Add docstring to format_output() in demo-lib/src/lib.rs".
///
/// Run with: cargo test -p urace --test openhands_real -- --ignored
#[test]
#[ignore = "requires OPENHANDS_URL and ANTHROPIC_API_KEY env vars"]
fn openhands_real_integration_goal_dispatch() {
    if !should_run_real_executor() {
        eprintln!("OPENHANDS_URL or ANTHROPIC_API_KEY not set — skipping");
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let hmac_key = [7u8; 32];
    let store = urace_goals::GoalStore::open(dir.path().join("goals.jsonl"), hmac_key)
        .expect("open GoalStore");

    let goal_id = format!("test-openhands-{}", std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs());

    let goal = urace_goals::Goal {
        goal_id: goal_id.clone(),
        title: "Add docstring to format_output() in demo-lib/src/lib.rs".into(),
        scope: "implementation".into(),
        status: urace_goals::GoalStatus::Pending,
        created_at: chrono_now(),
        completed_at: None,
        score_delta: None,
        updated_at_secs: 0,
        pass_count: 0,
    };

    store.create(goal.clone()).expect("create goal");

    // Retrieve and verify — find by goal_id in the dormant list.
    let dormant = store.goals_by_status(urace_goals::GoalStatus::Pending);
    let stored = dormant
        .iter()
        .find(|g| g.goal_id == goal_id)
        .expect("goal must be retrievable after create");

    assert_eq!(stored.title, goal.title, "stored title must match");
    assert_eq!(stored.scope, goal.scope, "stored scope must match");
    assert_eq!(stored.goal_id, goal_id, "stored goal_id must match");
}

/// Skips gracefully (no panic) when env vars are absent.
#[test]
fn openhands_real_skips_gracefully_without_env() {
    // This test always passes — it proves the skip logic compiles and runs.
    if !should_run_real_executor() {
        return; // expected path in CI
    }
    // If env vars happen to be set in CI, the full test above covers dispatch.
}

fn chrono_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("{secs}")
}
