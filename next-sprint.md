# URACE Sprint 13 — Stuck-Goal Recovery + Active-Goal Timeout

**Sprint start:** 2026-12-04
**Objective:** Wire stuck-goal recovery into the runtime loop. Goals that reach `Active` status and never complete (executor crash, dispatch timeout, never picked up) stay `Active` forever. After Sprint 12's replay fix, these now also persist across restarts. The fix: each cycle, scan `list_in_progress()`, find goals whose `updated_at_secs` is older than a configurable timeout, and call `reset_to_dormant()` to recycle them back to `Pending`.

---

## Context: What Sprints 1–12 Delivered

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

**The stuck-goal bug in detail:**

When `derive_work_from_goals()` posts a task for a goal, it does NOT mark the goal Active:
```rust
// derive_work_from_goals() — current implementation
let task = WorkTask { task_id: format!("auto-goal-{}", goal.goal_id), ... };
ctx.work_market.post_task(task)?;
// ← goal.status remains Pending; never transitions to Active
```

Consequence: `list_in_progress()` returns nothing (all goals stay Pending), so stuck-goal detection never fires. And if the executor never picks up the task, the goal stays Pending indefinitely but the task may expire — leaving the goal stuck in a "queued but not running" limbo.

The full fix requires two parts:
1. Mark a goal `Active` when work is derived from it.
2. Detect goals that have been `Active` too long and reset them.

---

## Phase 1: Mark Goal Active When Work Is Derived

### 1.1 — Add `GoalStore::mark_active()`

```rust
/// Transition a goal from Pending → Active, recording the transition time.
pub fn mark_active(&self, goal_id: &str) -> Result<(), GoalError> {
    let mut goal = self.goals.get_mut(goal_id)
        .ok_or_else(|| GoalError::NotFound { goal_id: goal_id.to_owned() })?;
    if matches!(goal.status, GoalStatus::Completed | GoalStatus::Cancelled) {
        return Err(GoalError::InvalidTransition {
            goal_id: goal_id.to_owned(),
            status: goal.status.clone(),
        });
    }
    goal.status = GoalStatus::Active;
    goal.updated_at_secs = current_unix_secs();
    self.journal.append(
        "GOAL_ACTIVATED",
        json!({ "goal_id": goal_id, "activated_at": goal.updated_at_secs }),
    )?;
    Ok(())
}
```

### 1.2 — Replay `GOAL_ACTIVATED` entries

Add a `"GOAL_ACTIVATED"` arm to the replay loop in `GoalStore::open()`:
```rust
"GOAL_ACTIVATED" => {
    if let Some(goal_id) = entry.payload.get("goal_id").and_then(|v| v.as_str()) {
        if let Some(mut g) = goals.get_mut(goal_id) {
            g.status = GoalStatus::Active;
            if let Some(ts) = entry.payload.get("activated_at").and_then(|v| v.as_u64()) {
                g.updated_at_secs = ts;
            }
        }
    }
}
```

### 1.3 — Call `mark_active()` in `derive_work_from_goals()`

After `ctx.work_market.post_task(task)` succeeds, call:
```rust
let _ = ctx.goal_store.mark_active(&goal.goal_id);
```
Ignore errors (best-effort; goal stays Pending if mark_active fails, which is safe — it will just be re-derived next cycle).

---

## Phase 2: Stuck-Goal Detection in the Runtime Loop

### 2.1 — Add `stuck_goal_timeout_secs` to `AutoGoalsConfig`

```rust
pub struct AutoGoalsConfig {
    pub enabled: bool,
    pub replenish_backlog: bool,
    pub max_task_age_cycles: u64,
    /// Goals in Active status older than this are reset to Pending (0 = disabled).
    #[serde(default)]
    pub stuck_goal_timeout_secs: u64,
}
```

Default: `0` (disabled; callers that want recovery set a non-zero value). The cold-start seeder in tests uses `RuntimeConfig::default()` which will have `stuck_goal_timeout_secs = 0` — no change to existing test behaviour.

### 2.2 — Add `check_stuck_goals()` helper in `runtime_loop.rs`

```rust
fn check_stuck_goals(ctx: &LoopContext) {
    let timeout = ctx.config.auto_goals.stuck_goal_timeout_secs;
    if timeout == 0 {
        return;
    }
    let now = urace_goals::current_unix_secs();
    for goal in ctx.goal_store.list_in_progress() {
        if now.saturating_sub(goal.updated_at_secs) >= timeout {
            let _ = ctx.goal_store.reset_to_dormant(&goal.goal_id);
        }
    }
}
```

### 2.3 — Call `check_stuck_goals()` in `run_one_cycle()`

Insert after `expire_stale_tasks(ctx)` at the top of the cycle:
```rust
expire_stale_tasks(ctx);
check_stuck_goals(ctx);
```

---

## Phase 3: Tests

### 3.1 — `mark_active_transitions_pending_to_active`

```rust
#[test]
fn mark_active_transitions_pending_to_active() {
    let dir = TempDir::new().unwrap();
    let store = GoalStore::open(dir.path().join("g.jsonl"), KEY).unwrap();
    store.create(goal("g1")).unwrap();
    store.mark_active("g1").unwrap();
    let active = store.list_in_progress();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].goal_id, "g1");
}
```
(This test lives in `urace-goals/src/goal.rs`'s `#[cfg(test)]` block.)

### 3.2 — `goal_activated_status_survives_restart`

```rust
#[test]
fn goal_activated_status_survives_restart() {
    let dir = tempdir().unwrap();
    {
        let store = GoalStore::open(dir.path().join("g.jsonl"), KEY).unwrap();
        store.create(goal("g1")).unwrap();
        store.mark_active("g1").unwrap();
    }
    // Reopen — replay must restore Active status.
    let store2 = GoalStore::open(dir.path().join("g.jsonl"), KEY).unwrap();
    let in_progress = store2.list_in_progress();
    assert_eq!(in_progress.len(), 1, "Active goal must survive restart");
}
```

### 3.3 — `stuck_goal_is_reset_to_pending` (in `runtime_loop.rs` tests)

```rust
#[test]
fn stuck_goal_is_reset_to_pending() {
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    cfg.auto_goals.stuck_goal_timeout_secs = 1; // 1-second timeout
    let ctx = make_ctx_with_config(dir.path(), cfg);
    // Create a goal and mark it Active with an old timestamp.
    let g = urace_goals::Goal {
        goal_id: "stuck-g".into(),
        title: "Stuck".into(),
        scope: "testing".into(),
        status: urace_goals::GoalStatus::Active,
        created_at: "0".into(),
        completed_at: None,
        score_delta: None,
        updated_at_secs: 0, // epoch — far in the past
    };
    ctx.goal_store.create(g).unwrap();
    check_stuck_goals(&ctx);
    // Goal must have been reset to Pending.
    let active = ctx.goal_store.list_in_progress();
    assert!(active.is_empty(), "stuck goal must be reset to Pending");
    let all = ctx.goal_store.active_goals();
    assert!(all.iter().any(|g| g.goal_id == "stuck-g"), "reset goal must still be in active set as Pending");
}
```

### 3.4 — `non_stuck_goal_is_not_reset`

```rust
#[test]
fn non_stuck_goal_is_not_reset() {
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    cfg.auto_goals.stuck_goal_timeout_secs = 3600; // 1-hour timeout
    let ctx = make_ctx_with_config(dir.path(), cfg);
    let now = urace_goals::current_unix_secs();
    let g = urace_goals::Goal {
        goal_id: "fresh-g".into(),
        title: "Fresh".into(),
        scope: "testing".into(),
        status: urace_goals::GoalStatus::Active,
        created_at: "0".into(),
        completed_at: None,
        score_delta: None,
        updated_at_secs: now, // just now
    };
    ctx.goal_store.create(g).unwrap();
    check_stuck_goals(&ctx);
    // Goal must NOT have been reset.
    let in_progress = ctx.goal_store.list_in_progress();
    assert_eq!(in_progress.len(), 1, "fresh goal must not be reset");
}
```

---

## Phase 4: DoD Regression Pass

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

## Definition of Done — Sprint 13

1. `GoalStore::mark_active()` transitions a goal from Pending/Active → Active and journals `GOAL_ACTIVATED`.
2. `GOAL_ACTIVATED` entries are replayed in `GoalStore::open()` — Active status survives restart.
3. `derive_work_from_goals()` calls `mark_active()` after successfully posting a task.
4. `check_stuck_goals()` resets Active goals older than `stuck_goal_timeout_secs` to Pending.
5. `stuck_goal_is_reset_to_pending` and `non_stuck_goal_is_not_reset` tests pass.
6. `goal_activated_status_survives_restart` test passes.
7. `cargo clippy --all-targets -- -D warnings` exits clean.
8. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 14

| Item | Reason |
|---|---|
| Multi-peer acceptance | Requires ≥ 2 nodes with `IndependentValidator` evidence |
| Live OpenHands server test | Requires `openhands` binary installed locally |
| P2P bootstrap automation | Requires live socket and peer discovery |
| Cedar / OPA policy wiring | No policy corpus defined yet |
| SPIFFE/SPIRE workload identity | Multi-executor deployment not yet validated |
| Sigstore live bundle verification | Requires Rekor transparency log |
| Settlement of mint signals via live rail | Requires live Lightning or EVM endpoint |
| Executor feedback loop | Heuristic tuning needs empirical data |
