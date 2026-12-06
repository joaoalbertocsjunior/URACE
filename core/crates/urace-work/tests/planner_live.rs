//! Live integration test for AnyPlanner — requires ANTHROPIC_API_KEY.
//!
//! Run with:
//!   ANTHROPIC_API_KEY=sk-ant-... cargo test -p urace-work --features live_planner_test -- planner_live
//!
//! The test is a no-op (passes immediately) when the env var is absent, so it
//! never blocks CI.

#[cfg(feature = "live_planner_test")]
mod planner_live {
    use urace_work::any_planner::{AnyPlanner, PlannerKind};
    use serde_json::Value;

    #[test]
    fn live_claude_planner_returns_plan_with_id() {
        // Skip silently when no key is configured — this test only fires live.
        if std::env::var("ANTHROPIC_API_KEY").is_err() {
            eprintln!("planner_live: ANTHROPIC_API_KEY not set — skipping");
            return;
        }

        let planner = AnyPlanner::new_from_env(60);

        // 1. Claude provider must be active.
        let kinds = planner.active_planners();
        assert!(
            kinds.contains(&PlannerKind::Claude),
            "expected PlannerKind::Claude in active_planners(), got {:?}",
            kinds
        );

        // 2. maybe_plan must return a non-empty plan.
        let goals = vec![serde_json::json!({
            "goal_id": "test-goal-1",
            "title": "Add a health-check endpoint",
            "scope": "implementation",
            "status": "active",
        })];
        let metrics = serde_json::json!({ "pending_work": 0, "failed_syncs": 0 });

        let result = planner.maybe_plan(&goals, &metrics, "integration-test", "reasoning");
        let plan = result.expect("maybe_plan must not error with a valid key");
        let plan = plan.expect("maybe_plan must return Some(_) when Claude provider is active");

        // 3. Result must be a non-empty task array.
        let tasks = match &plan {
            Value::Array(arr) => arr,
            other => panic!("expected Value::Array, got {:?}", other),
        };
        assert!(!tasks.is_empty(), "plan must contain at least one task");

        // 4. First task must have an \"id\" field.
        let first = &tasks[0];
        assert!(
            first.get("id").is_some(),
            "first task must have an \"id\" field; got {:?}",
            first
        );
    }
}
