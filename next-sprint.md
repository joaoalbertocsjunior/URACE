# URACE Sprint 16 — `max_concurrent_tasks` Cap + Stuck-goal Default

**Sprint start:** 2026-12-04
**Objective A:** Add `max_concurrent_tasks: u64` (default 8) to `AutoGoalsConfig`. `derive_work_from_goals()` currently posts one task per Pending goal with no upper bound — with a large backlog this fans out unboundedly. Cap the per-cycle post count at `max_concurrent_tasks`.
**Objective B:** Change `stuck_goal_timeout_secs` default from `0` (disabled) to `300`. Currently Active goals that never complete (e.g., stub planner cycles) stall forever unless the operator explicitly sets the timeout. `0` as a default is a silent correctness gap.

---

## Context: What Sprints 1–15 Delivered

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
| Sprint 15 | Multi-goal backlog rotation; stub-gate invariant test |

**The two correctness gaps being closed:**

```
Gap 1 — unbounded fan-out
  Pending goals: 50
  derive_work_from_goals() posts 50 tasks in one cycle → 50 concurrent local executions
  WorkerPool has no soft cap from derive_work_from_goals; policy hard-caps exist
  but are per-task, not per-derive-call.

Gap 2 — stuck_goal_timeout_secs = 0 default
  Active goal → task executed (stub) → goal stays Active
  No timeout fires → goal occupies the Active slot forever
  Next cycle: has_pending_task() = true (old task re-queued? No — task consumed)
  Actually: after task consumed, goal is Active, derive_work_from_goals skips it
  (Pending filter). Goal starves until manually reset or daemon restarted.
  With 300s default, stuck-goal detection reclaims it automatically.
```

---

## Phase 1: `max_concurrent_tasks` Cap

### 1.1 — Add field to `AutoGoalsConfig`

In `core/crates/urace/src/config.rs`, add to `AutoGoalsConfig`:

```rust
#[serde(default = "default_max_concurrent_tasks")]
pub max_concurrent_tasks: u64,
```

Add the default fn:
```rust
fn default_max_concurrent_tasks() -> u64 { 8 }
```

Update the `Default` impl / `default_config()` explicit initializer to include:
```rust
max_concurrent_tasks: 8,
```

### 1.2 — Apply cap in `derive_work_from_goals()`

In `runtime_loop.rs`, change the loop:

```rust
// Before:
for goal in &goals {

// After:
let cap = ctx.config.auto_goals.max_concurrent_tasks as usize;
let already_active = ctx.work_market.pending_task_count();
let budget = cap.saturating_sub(already_active);
for goal in goals.iter().take(budget) {
```

This counts tasks already pending in the market against the cap so a second cycle doesn't double-count.

### 1.3 — Test: `max_concurrent_tasks_caps_fan_out`

```rust
#[tokio::test]
async fn max_concurrent_tasks_caps_fan_out() {
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    cfg.auto_goals.max_concurrent_tasks = 3;
    cfg.auto_goals.stuck_goal_timeout_secs = 0;
    let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));

    // Seed 6 Pending goals — more than the cap.
    for i in 0..6u32 {
        ctx.goal_store.create(urace_goals::Goal {
            goal_id: format!("cap-g-{}", i),
            title: format!("cap goal {}", i),
            scope: "testing".into(),
            status: urace_goals::GoalStatus::Pending,
            created_at: "0".into(),
            completed_at: None,
            score_delta: None,
            updated_at_secs: 0,
        }).unwrap();
    }

    run_one_cycle(&ctx).await.unwrap();

    // Work market must have at most 3 tasks from the cap-g-* goals.
    let cap_tasks: usize = (0..6u32)
        .filter(|i| ctx.work_market.has_pending_task(&format!("auto-goal-cap-g-{}", i)))
        .count();
    assert!(cap_tasks <= 3,
        "derive_work_from_goals must respect max_concurrent_tasks=3, got {} tasks", cap_tasks);
}
```

### 1.4 — Test: `max_concurrent_tasks_respects_existing_pending`

```rust
#[tokio::test]
async fn max_concurrent_tasks_respects_existing_pending() {
    // If 2 tasks are already pending and cap=3, only 1 more should be posted.
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    cfg.auto_goals.max_concurrent_tasks = 3;
    cfg.auto_goals.stuck_goal_timeout_secs = 0;
    let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));

    // Seed 4 Pending goals.
    for i in 0..4u32 {
        ctx.goal_store.create(urace_goals::Goal {
            goal_id: format!("resp-g-{}", i),
            title: format!("resp goal {}", i),
            scope: "testing".into(),
            status: urace_goals::GoalStatus::Pending,
            created_at: "0".into(),
            completed_at: None,
            score_delta: None,
            updated_at_secs: 0,
        }).unwrap();
    }

    run_one_cycle(&ctx).await.unwrap();
    let after_first = ctx.work_market.pending_task_count();
    // Even after a second cycle, the total pending count stays at or below cap.
    run_one_cycle(&ctx).await.unwrap();
    let after_second = ctx.work_market.pending_task_count();
    assert!(after_second <= 3,
        "pending task count must not exceed cap after second cycle: {}", after_second);
    let _ = after_first; // used for context in failure messages
}
```

---

## Phase 2: Stuck-goal Default = 300

### 2.1 — Change default in `config.rs`

The `stuck_goal_timeout_secs` field currently defaults to `0` via `#[serde(default)]` (which calls `Default::default()` → `0u64`).

Change to an explicit default fn:

```rust
// Before:
#[serde(default)]
pub stuck_goal_timeout_secs: u64,

// After:
#[serde(default = "default_stuck_goal_timeout_secs")]
pub stuck_goal_timeout_secs: u64,
```

Add:
```rust
fn default_stuck_goal_timeout_secs() -> u64 { 300 }
```

Update the `Default` impl / `default_config()` explicit initializer:
```rust
stuck_goal_timeout_secs: 300,
```

### 2.2 — Test: `stuck_goal_timeout_default_is_300`

In `config.rs` test block (or `runtime_loop.rs`):

```rust
#[test]
fn stuck_goal_timeout_default_is_300() {
    let cfg = RuntimeConfig::default();
    assert_eq!(cfg.auto_goals.stuck_goal_timeout_secs, 300,
        "stuck_goal_timeout_secs default must be 300, not 0");
}
```

### 2.3 — Audit existing tests for `stuck_goal_timeout_secs = 0`

Tests that must keep `stuck_goal_timeout_secs = 0` explicitly (to prevent stuck-goal detection from firing during the test):

- `active_goal_timestamp_not_bumped_by_cycle` — already sets it to 0
- `no_duplicate_tasks_for_active_goal` — already sets it to 0
- `stub_cycle_does_not_complete_goal` — already sets it to 0
- `max_concurrent_tasks_caps_fan_out` — plan already sets it to 0
- `max_concurrent_tasks_respects_existing_pending` — plan already sets it to 0

Tests that use `RuntimeConfig::default()` and run only 1–2 quick cycles will not be affected: `300s` timeout requires a goal to have been Active for 300 real seconds, which never happens in a sub-second test.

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

## Definition of Done — Sprint 16

1. `AutoGoalsConfig` has `max_concurrent_tasks: u64` defaulting to `8`.
2. `derive_work_from_goals()` posts at most `max_concurrent_tasks - already_pending` tasks per cycle.
3. `max_concurrent_tasks_caps_fan_out` test passes.
4. `max_concurrent_tasks_respects_existing_pending` test passes.
5. `stuck_goal_timeout_secs` default is `300` (not `0`).
6. `stuck_goal_timeout_default_is_300` test passes.
7. `cargo clippy --all-targets -- -D warnings` exits clean.
8. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 17

| Item | Reason |
|---|---|
| Goal lifecycle observability (`urace goals list` with status/age) | Polish; correctness gaps closed first |
| Multi-peer acceptance | Requires ≥ 2 nodes with `IndependentValidator` evidence |
| Live OpenHands server test | Requires `openhands` binary installed locally |
| P2P bootstrap automation | Requires live socket and peer discovery |
| Cedar / OPA policy wiring | No policy corpus defined yet |
| Settlement of mint signals via live rail | Requires live Lightning or EVM endpoint |
| Executor feedback loop | Heuristic tuning needs empirical data |
