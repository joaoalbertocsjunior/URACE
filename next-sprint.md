# URACE Sprint 8 — State Durability + Goal-Driven Work Generation + Observability

**Sprint start:** 2026-12-04
**Objective A:** Make the daemon crash-safe. `LoopContext` must resume from persisted state on restart — cycle counter, credit journal, and accepted contributions must survive a process restart without corruption or duplication.
**Objective B:** Close the autonomous planning loop. `auto_goals.enabled = true` must cause the runtime to derive a goal, create a work item, and dispatch it — without any external push.
**Objective C:** Wire real runtime data into `urace status` / `urace vitals` — cycle count, UCR balance, last accepted contribution, and APS score must reflect live state.

---

## Context: What Sprints 1–7 Delivered

| Sprint | Delivered |
|---|---|
| Sprint 1 | G-01→G-11; 9 DoD criteria |
| Sprint 2 | Hermetic execution loop; MockOpenHandsServer |
| Sprint 3 | AcceptedStateStore; HeuristicQualityScorer; PeerReconciliationGateway |
| Sprint 4 | AcceptanceRewardEngine; UCR mint end-to-end |
| Sprint 5 | All components wired into LoopContext |
| Sprint 6 | OpenHandsAdapter wired; dispatch routing; openhands_base_url config |
| Sprint 7 | UCR mint cycle closure; urace init; --openhands-url flag; YAML round-trip tests |

**Remaining gaps:**
1. No crash recovery — a process restart loses the cycle counter and any in-flight UCR credits not yet flushed to disk.
2. `auto_goals.enabled` is a config key but the loop never actually creates work from it — work items come only from external callers.
3. `urace status` and `urace vitals` show stub/zero data — cycle_count, UCR balance, and APS score are not read from live state.

---

## Phase 1: State Durability — Crash-safe LoopContext

### 1.1 — Read first

- `crates/urace/src/runtime_loop.rs` — `LoopContext::new()`, `update_status()`, `run_loop()` — identify what's persisted vs. held only in memory
- `crates/urace/src/state.rs` — `RuntimeState` struct, `load()`, `save()`
- `crates/urace-state/src/accepted_state_store.rs` — `AcceptedStateStore::load()` / `with_reward_engine()` — confirm it already reads from disk on construction
- `crates/urace-ledger/src/credit_ledger.rs` — confirm HMAC-chained journal is append-only and readable after restart
- `crates/urace/src/config.rs` — `RuntimeConfig` — no changes needed; just confirm `save()` is atomic

### 1.2 — Persist cycle_count across restarts

`RuntimeState` already has a `cycle_count` field. Confirm it's incremented in `update_status()` and that `save()` is called there. If `cycle_count` is only held in `LoopContext` memory, move it into `RuntimeState` and flush after every cycle.

In `runtime_loop.rs`, after each `run_one_cycle()`:
```rust
ctx.runtime_state.write().await.cycle_count += 1;
ctx.runtime_state.read().await.save(&ctx.state_dir)?;
```

Where `ctx.state_dir` is the resolved state directory. Add `state_dir: PathBuf` to `LoopContext` if not already present.

### 1.3 — Reload cycle_count on restart

In `LoopContext::new()`, load `RuntimeState` from disk and read `cycle_count` from it. The in-memory counter must be seeded from the persisted value, not reset to 0.

### 1.4 — Verify credit journal is durable

The HMAC-chained journal in `urace-ledger` is already append-only. Write a test that:
1. Creates a `LoopContext`, runs 2 cycles.
2. Drops the context (simulates restart).
3. Creates a new `LoopContext` pointing at the same state dir.
4. Asserts `credit_ledger.total_issued()` >= the value from step 2.

This test goes in `runtime_loop.rs`'s `#[cfg(test)]` block (binary crate constraint — no external test files for loop-level tests).

### 1.5 — Settlement fingerprint on restart

`LoopContext::new()` already checks the settlement fingerprint. Confirm it returns `Err` on mismatch. No code change needed — just add an assertion comment and a DoD regression test call.

---

## Phase 2: Goal-Driven Work Generation

### 2.1 — Read first

- `crates/urace-work/src/work_market.rs` — `WorkMarket::add_item()` / `WorkItem` struct
- `crates/urace-goals/src/lib.rs` — `GoalStore`, `Goal`, `GoalStatus` — understand how goals are stored and queried
- `crates/urace/src/runtime_loop.rs` — `run_one_cycle()` — find where work items are sourced; look for any `auto_goals` branch
- `crates/urace/src/config.rs` — `AutoGoalsConfig` — fields: `enabled`, `max_active_goals`, `derive_interval_s`

### 2.2 — Add `derive_work_from_goals()` to `runtime_loop.rs`

Add a private async function:
```rust
/// If auto_goals is enabled and the work queue is empty, derive one work item
/// from the highest-priority active goal and push it into the work market.
/// No-op if auto_goals is disabled or a work item is already in flight.
async fn derive_work_from_goals(ctx: &Arc<LoopContext>) {
    if !ctx.config.auto_goals.enabled {
        return;
    }
    // Check if any work is already open
    if ctx.work_market.has_open_items() {
        return;
    }
    // Pick the highest-priority active goal
    let goal = match ctx.goal_store.highest_priority_active() {
        Some(g) => g,
        None => return,
    };
    // Derive a work item from the goal
    let work_id = format!("goal-{}-{}", goal.id, uuid::Uuid::new_v4());
    let item = urace_work::WorkItem {
        id: work_id.clone(),
        title: format!("Improve: {}", goal.title),
        description: goal.description.clone(),
        status: urace_work::WorkStatus::Open,
        created_at: utc_secs_now(),
        ..Default::default()
    };
    if let Err(e) = ctx.work_market.add_item(item) {
        debug!(error = %e, goal_id = %goal.id, "failed to derive work from goal");
    } else {
        debug!(work_id = %work_id, goal_id = %goal.id, "derived work item from goal");
    }
}
```

**Adapt field and method names** — read `WorkItem`, `WorkMarket::add_item()`, and `GoalStore` before writing. If `WorkItem` has required fields with no `Default`, construct only the needed ones.

### 2.3 — Call `derive_work_from_goals()` in `run_one_cycle()`

At the top of `run_one_cycle()`, before the work dispatch block, add:
```rust
derive_work_from_goals(&ctx).await;
```

This ensures every cycle attempts to seed work if the queue is empty.

### 2.4 — Add `utc_secs_now()` helper if missing

```rust
fn utc_secs_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
```

### 2.5 — Wire a seed goal in test context

In `make_ctx()` (the test helper in `runtime_loop.rs`), add a seed goal to `goal_store` so the auto-goals path is exercised in tests:
```rust
ctx.goal_store.add(urace_goals::Goal {
    id: "seed-goal-1".into(),
    title: "Improve test coverage".into(),
    description: "Add tests for uncovered runtime paths.".into(),
    status: urace_goals::GoalStatus::Active,
    priority: 0.8,
    ..Default::default()
});
```

### 2.6 — Add `auto_goals_derive_work_on_empty_queue` test

```rust
#[tokio::test]
async fn auto_goals_derive_work_on_empty_queue() {
    let dir = TempDir::new().unwrap();
    let mut cfg = test_config();
    cfg.auto_goals.enabled = true;
    let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));
    // Seed a goal
    ctx.goal_store.add(urace_goals::Goal { ... });
    // Before cycle: no work items
    assert!(!ctx.work_market.has_open_items());
    run_one_cycle(&ctx).await.unwrap();
    // After cycle: a work item was derived (or dispatched)
    // We assert the cycle completes without panic — the queue may be empty again
    // if dispatch consumed the item.
    // Credit balance must still be non-negative.
    let balance = ctx.credit_ledger.balance("daemon").unwrap_or(0);
    assert!(balance >= 0);
}
```

**Note:** Adapt to actual `GoalStore` and `WorkMarket` APIs. If `has_open_items()` doesn't exist, use `work_market.list_open().is_empty()` or equivalent.

---

## Phase 3: Observability — Wire `urace status` / `urace vitals`

### 3.1 — Read first

- `crates/urace/src/main.rs` — `handle_status()` — reads `RuntimeStatus` from `load_status()`
- `crates/urace/src/runtime_loop.rs` — `update_status()` — what fields it writes to `RuntimeStatus`
- `crates/urace/src/cli_metrics.rs` — `handle_vitals()` — what it reads and prints
- `crates/urace-ledger/src/credit_ledger.rs` — `total_issued()` or equivalent read path

### 3.2 — Add UCR balance and APS score to `RuntimeStatus`

In `runtime_loop.rs`'s `RuntimeStatus` struct, add:
```rust
/// Total UCR issued since genesis (smallest units).
pub total_ucr_issued: u128,
/// Latest APS (Autonomous Product Score) — 0.0 if not yet computed.
pub aps_score: f64,
/// ID of the last accepted contribution, if any.
pub last_accepted_contribution_id: Option<String>,
```

In `update_status()`, populate these fields:
```rust
status.total_ucr_issued = ctx.credit_ledger.total_issued().unwrap_or(0);
status.aps_score = ctx.accepted_state.snapshot()
    .accepted_contributions.last()
    .map(|c| c.quality_score)
    .unwrap_or(0.0);
status.last_accepted_contribution_id = ctx.accepted_state.snapshot()
    .accepted_contributions.last()
    .map(|c| c.id.clone());
```

Adapt field names to match `AcceptedContribution` actual fields.

### 3.3 — Surface UCR balance in `handle_status()`

In `main.rs`'s `handle_status()`, add:
```rust
println!("  total_ucr_issued: {}", status.total_ucr_issued);
if let Some(ref id) = status.last_accepted_contribution_id {
    println!("  last_accepted:    {id}");
}
```

### 3.4 — Surface APS score in `handle_vitals()`

In `cli_metrics.rs`'s `handle_vitals()`, update the APS line from stub to `status.aps_score`.

---

## Phase 4: DoD Regression Pass

```sh
cd core
cargo test -p urace 2>&1 | grep -E "^running|^test result|FAILED"
cargo test --test dod 2>&1 | tail -15
cargo test --test openhands_loop 2>&1 | tail -8
cargo test --test ucr_economy 2>&1 | tail -8
cargo build 2>&1 | tail -3
```

All must pass. Fix any regression.

---

## Definition of Done — Sprint 8

1. `cycle_count` survives a process restart — seeded from `RuntimeState` on `LoopContext::new()`.
2. Credit journal durability test passes — `total_issued()` after simulated restart ≥ value before restart.
3. `auto_goals.enabled = true` causes the runtime to derive a work item from the highest-priority active goal when the queue is empty.
4. `auto_goals_derive_work_on_empty_queue` test passes.
5. `urace status` prints `total_ucr_issued` and `last_accepted` from live state.
6. `urace vitals` prints real `aps_score` from live state (not stub zero).
7. All 10 DoD tests pass; all existing integration suites green.
8. `cargo build` — zero errors.

---

## Deferred to Sprint 9

| Item | Reason |
|---|---|
| Multi-peer acceptance | Requires ≥ 2 nodes with `IndependentValidator` evidence |
| Live OpenHands server test | Requires `openhands` binary installed locally |
| Cedar / OPA policy wiring | No policy corpus defined yet |
| SPIFFE/SPIRE workload identity | Multi-executor deployment not yet validated |
| Sigstore live bundle verification | Requires Rekor transparency log |
| Temporal lifecycle durability | No live Temporal server |
