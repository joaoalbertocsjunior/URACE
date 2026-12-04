# URACE Sprint 15 — Multi-goal Backlog Rotation + Stub-gate Invariant Test

**Sprint start:** 2026-12-04
**Objective A:** Change `derive_work_from_goals()` to post one task per Pending goal (not just the top one). Currently the function sorts all Pending goals by score, picks the first, posts one task, and returns. With a backlog of N Pending goals, goals 2…N starve until goal 1 completes or is timed out.
**Objective B:** Add a test verifying that stub-planner cycles do NOT advance goals to `Completed`. The `real_work = ctx.planner_kind != "stub"` gate in `advance_goal_from_task()` causes an early return when `real_work = false` — this invariant is currently untested.

---

## Context: What Sprints 1–14 Delivered

| Sprint | Delivered |
|---|---|
| Sprint 1 | G-01→G-11; 9 DoD criteria |
| Sprint 2 | Hermetic execution loop; MockOpenHandsServer |
| Sprint 3 | AcceptedStateStore; HeuristicQualityScorer; PeerReconciliationGateway |
| Sprint 4 | AcceptanceRewardEngine; UCR mint end-to-end |
| Sprint 5 | All components wired into LoopContext |
| Sprint 6 | OpenHandsAdapter wired; dispatch routing; openhands_base_url config |
| Sprint 7 | UCR mint cycle closure; urace init; --openhands-url flag |
| Sprint 8 | State durability; goal-driven work derivation; observability fields |
| Sprint 9 | Goal completion loop closure; cost tracking verified |
| Sprint 10 | Cold-start goal seeding; mint signal confirmation; urace doctor |
| Sprint 11 | Goal CLI wired to live GoalStore; stale task GC |
| Sprint 12 | GoalStore journal replay; workspace lint clean |
| Sprint 13 | Stuck-goal recovery; mark_active(); GOAL_ACTIVATED journal entry |
| Sprint 14 | Pending-only work derivation; urace status subcommand |

**The backlog starvation bug in detail:**
```rust
// derive_work_from_goals() — current implementation
let mut goals: Vec<_> = ctx.goal_store.active_goals()
    .into_iter()
    .filter(|g| g.status == urace_goals::GoalStatus::Pending)
    .collect();
goals.sort_by_key(|g| std::cmp::Reverse(g.score_delta.unwrap_or(0)));
let goal = &goals[0];         // ← always the first (highest-scored) Pending goal
// posts one task, marks it Active, returns
```
Consequence: with two Pending goals A (score 10) and B (score 5), every cycle posts a task for A and marks A Active. Once A is Active it's filtered out, so B gets one task on the next cycle — but only if A didn't loop back to Pending via stuck-goal detection first.

**The stub-gate invariant:**
```rust
async fn advance_goal_from_task(ctx: &Arc<LoopContext>, task_id: &str, real_work: bool) {
    if let Some(goal_id) = task_id.strip_prefix("auto-goal-") ... {
        if !real_work {
            return; // ← goals are never completed by stub cycles
        }
        ctx.goal_store.complete_with_executor(goal_id, 1, "daemon")...
    }
}
```
The gate is correct (prevents fake-work mint), but no test currently verifies it.

---

## Phase 1: Multi-goal Backlog Rotation

### 1.1 — Iterate over all Pending goals

In `derive_work_from_goals()`, replace the single-goal pick with a loop:

```rust
// Before (single-goal):
let goal = &goals[0];
let task_id = format!("auto-goal-{}", goal.goal_id);
// ... post one task, mark active, return

// After (multi-goal rotation):
for goal in &goals {
    let task_id = format!("auto-goal-{}", goal.goal_id);
    // Skip if a task already exists for this goal (idempotency guard).
    if ctx.work_market.has_pending_task(&task_id) {
        continue;
    }
    let task = WorkTask { task_id: task_id.clone(), ... };
    if ctx.work_market.post_task(task).is_ok() {
        let _ = ctx.goal_store.mark_active(&goal.goal_id);
    }
}
```

**Idempotency guard**: before posting a task, check whether a task with that `task_id` already exists in the work market. If it does, skip — the goal is already dispatched. This prevents double-posting when the loop runs again next cycle before the first task completes.

The `has_pending_task(task_id: &str) -> bool` method needs to be added to `WorkMarket` (see §1.2).

### 1.2 — Add `has_pending_task()` to `WorkMarket`

In `core/crates/urace-work/src/work_market.rs`, add:

```rust
/// Returns true if a task with this ID exists in the pending queue.
pub fn has_pending_task(&self, task_id: &str) -> bool {
    self.tasks.contains_key(task_id)
}
```

`tasks` is the existing `DashMap<String, WorkTask>` keyed by `task_id`.

### 1.3 — Test: `two_pending_goals_both_get_tasks`

```rust
#[tokio::test]
async fn two_pending_goals_both_get_tasks() {
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));

    // Seed two Pending goals.
    for id in ["g-alpha", "g-beta"] {
        ctx.goal_store.create(urace_goals::Goal {
            goal_id: id.into(),
            title: id.into(),
            scope: "testing".into(),
            status: urace_goals::GoalStatus::Pending,
            created_at: "0".into(),
            completed_at: None,
            score_delta: None,
            updated_at_secs: 0,
        }).unwrap();
    }

    run_one_cycle(&ctx).await.unwrap();

    // Both goals must now be Active and each have a task in the work market.
    let in_progress = ctx.goal_store.list_in_progress();
    let active_ids: Vec<_> = in_progress.iter()
        .filter(|g| g.status == urace_goals::GoalStatus::Active)
        .map(|g| g.goal_id.as_str())
        .collect();
    assert!(active_ids.contains(&"g-alpha"), "g-alpha must be Active");
    assert!(active_ids.contains(&"g-beta"), "g-beta must be Active");
}
```

### 1.4 — Test: `no_duplicate_tasks_for_active_goal`

```rust
#[tokio::test]
async fn no_duplicate_tasks_for_active_goal() {
    // Run two cycles: after the first cycle both goals are Active.
    // The second cycle must NOT post duplicate tasks.
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    cfg.auto_goals.stuck_goal_timeout_secs = 0; // disable stuck-goal detection
    let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));

    ctx.goal_store.create(urace_goals::Goal {
        goal_id: "dup-g".into(),
        title: "dup".into(),
        scope: "testing".into(),
        status: urace_goals::GoalStatus::Pending,
        created_at: "0".into(),
        completed_at: None,
        score_delta: None,
        updated_at_secs: 0,
    }).unwrap();

    run_one_cycle(&ctx).await.unwrap();
    let count_after_1 = ctx.work_market.pending_task_count();
    run_one_cycle(&ctx).await.unwrap();
    let count_after_2 = ctx.work_market.pending_task_count();

    // Task count must not grow (idempotency).
    assert!(count_after_2 <= count_after_1,
        "pending task count must not increase on second cycle: {} -> {}", count_after_1, count_after_2);
}
```

---

## Phase 2: Stub-gate Invariant Test

### 2.1 — Test: `stub_cycle_does_not_complete_goal`

```rust
#[tokio::test]
async fn stub_cycle_does_not_complete_goal() {
    // With planner_kind == "stub", running a full cycle must not advance a goal
    // from Active to Completed. The advance_goal_from_task() early-return gate
    // prevents fake-work mint.
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    cfg.auto_goals.stuck_goal_timeout_secs = 0;
    let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));

    // The test helper make_ctx_with_config uses planner_kind = "stub" (no ANTHROPIC_API_KEY).
    // Confirm assumption.
    assert_eq!(ctx.planner_kind, "stub", "test requires stub planner");

    ctx.goal_store.create(urace_goals::Goal {
        goal_id: "stub-g".into(),
        title: "stub goal".into(),
        scope: "testing".into(),
        status: urace_goals::GoalStatus::Pending,
        created_at: "0".into(),
        completed_at: None,
        score_delta: None,
        updated_at_secs: 0,
    }).unwrap();

    run_one_cycle(&ctx).await.unwrap();

    // The goal must NOT be Completed — stub cycles suppress goal advancement.
    let goals = ctx.goal_store.list_in_progress();
    for g in &goals {
        assert_ne!(g.status, urace_goals::GoalStatus::Completed,
            "stub cycle must not complete goal {}", g.goal_id);
    }
    // Completed list must also be empty.
    assert_eq!(ctx.goal_store.list_completed().len(), 0,
        "stub cycle must not produce completed goals");
}
```

**Note on `planner_kind` visibility**: `LoopContext.planner_kind` must be `pub` for the test assertion. Verify this field is already `pub` in `runtime_loop.rs`; if not, change `planner_kind: String` to `pub planner_kind: String` in `LoopContext`.

---

## Phase 3: DoD Regression Pass

```sh
cd core
cargo test -p urace -- 2>&1 | grep -E "^running|^test result|FAILED"
cargo test --test dod 2>&1 | tail -15
cargo test --test openhands_loop 2>&1 | tail -8
cargo test --test ucr_economy 2>&1 | tail -8
cargo build 2>&1 | tail -3
cargo clippy --all-targets -- -D warnings 2>&1 | grep "^error" | wc -l
# Must be 0
```

---

## Definition of Done — Sprint 15

1. `derive_work_from_goals()` iterates over ALL Pending goals and posts one task per goal.
2. `has_pending_task()` added to `WorkMarket`; idempotency guard prevents duplicate tasks.
3. `two_pending_goals_both_get_tasks` test passes.
4. `no_duplicate_tasks_for_active_goal` test passes.
5. `stub_cycle_does_not_complete_goal` test passes.
6. `cargo clippy --all-targets -- -D warnings` exits clean.
7. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 16

| Item | Reason |
|---|---|
| `max_concurrent_tasks` config cap | Multi-goal rotation with configurable parallelism limit |
| Multi-peer acceptance | Requires ≥ 2 nodes with `IndependentValidator` evidence |
| Live OpenHands server test | Requires `openhands` binary installed locally |
| P2P bootstrap automation | Requires live socket and peer discovery |
| Cedar / OPA policy wiring | No policy corpus defined yet |
| Settlement of mint signals via live rail | Requires live Lightning or EVM endpoint |
| Executor feedback loop | Heuristic tuning needs empirical data |
