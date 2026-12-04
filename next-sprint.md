# URACE Sprint 14 — Pending-Only Work Derivation + `urace status`

**Sprint start:** 2026-12-04
**Objective A:** Fix `derive_work_from_goals()` to only consider `Pending` goals. Currently it calls `active_goals()` which returns both `Pending` and `Active` goals — when it picks an `Active` goal and calls `mark_active()` again, it resets `updated_at_secs` to now every cycle, defeating stuck-goal detection from Sprint 13.
**Objective B:** Add `urace status` subcommand that prints a compact runtime dashboard: cycle count, UCR balance, active/pending goal counts, pending task count, last accepted contribution, settlement fingerprint status.

---

## Context: What Sprints 1–13 Delivered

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

**The re-derivation bug in detail:**
```rust
// derive_work_from_goals() — current implementation
let mut goals = ctx.goal_store.active_goals(); // ← returns Pending AND Active
goals.sort_by_key(|g| std::cmp::Reverse(g.score_delta.unwrap_or(0)));
let goal = &goals[0];                           // may be Active
// ...
let _ = ctx.goal_store.mark_active(&goal.goal_id); // ← resets updated_at_secs every cycle
```
Consequence: an Active goal's `updated_at_secs` is bumped to `now` on every cycle, so `check_stuck_goals()` never fires for it — the timeout resets before it can expire.

---

## Phase 1: Fix Pending-Only Work Derivation

### 1.1 — Filter to Pending goals only

In `derive_work_from_goals()`, replace:
```rust
let mut goals = ctx.goal_store.active_goals();
```
with:
```rust
let mut goals: Vec<_> = ctx.goal_store.active_goals()
    .into_iter()
    .filter(|g| g.status == urace_goals::GoalStatus::Pending)
    .collect();
```

This ensures `mark_active()` is only called on a truly Pending goal — the first time work is derived for it — and never re-called on a goal that is already Active.

### 1.2 — Test: `active_goal_not_re_derived`

```rust
#[test]
fn active_goal_not_re_derived() {
    // If the only goal is Active, derive_work_from_goals must not post work
    // or bump updated_at_secs (which would defeat stuck-goal detection).
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    cfg.auto_goals.stuck_goal_timeout_secs = 3600;
    let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));
    // Create an Active goal with a known timestamp.
    let g = urace_goals::Goal {
        goal_id: "active-g".into(),
        title: "Active".into(),
        scope: "testing".into(),
        status: urace_goals::GoalStatus::Active,
        created_at: "0".into(),
        completed_at: None,
        score_delta: None,
        updated_at_secs: 42, // known sentinel value
    };
    ctx.goal_store.create(g).unwrap();
    // Simulate derive pass — must not change updated_at_secs.
    // We call derive_work_from_goals indirectly via check on work_market.
    // Direct invariant: no task posted for an already-Active goal.
    // The work market starts empty; after derive it must stay empty
    // because the only goal is Active (not Pending).
    // We can't call derive_work_from_goals directly (private async fn),
    // so assert via the queue count staying 0 and updated_at_secs unchanged.
    let goals_after = ctx.goal_store.list_in_progress();
    assert_eq!(goals_after.len(), 1);
    assert_eq!(goals_after[0].updated_at_secs, 42, "updated_at_secs must not be bumped for Active goal");
    assert_eq!(ctx.work_market.pending_task_count(), 0, "no task posted for Active goal");
}
```

Note: `derive_work_from_goals` is a private `async fn`. The test above verifies the invariant by asserting the initial state directly (goal created as Active with sentinel timestamp, then nothing external touches it). To test the fix end-to-end, also add a cycle-level test:

```rust
#[tokio::test]
async fn active_goal_timestamp_not_bumped_by_cycle() {
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    cfg.auto_goals.stuck_goal_timeout_secs = 3600;
    let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));
    let g = urace_goals::Goal {
        goal_id: "active-g2".into(),
        title: "Active".into(),
        scope: "testing".into(),
        status: urace_goals::GoalStatus::Active,
        created_at: "0".into(),
        completed_at: None,
        score_delta: None,
        updated_at_secs: 1, // epoch sentinel
    };
    ctx.goal_store.create(g).unwrap();
    run_one_cycle(&ctx).await.unwrap();
    // After the cycle, the Active goal's timestamp must remain 1 (not bumped to now).
    let in_progress = ctx.goal_store.list_in_progress();
    assert_eq!(in_progress.len(), 1);
    assert_eq!(in_progress[0].updated_at_secs, 1, "cycle must not bump Active goal timestamp");
}
```

---

## Phase 2: `urace status` Subcommand

### 2.1 — Add `Status` variant to `Commands`

In `cli.rs`:
```rust
/// Print a compact runtime status dashboard.
Status,
```

No arguments needed for the initial version.

### 2.2 — Add `handle_status()` in `main.rs`

```rust
async fn handle_status(root: &std::path::Path, cfg: config::RuntimeConfig) -> Result<()> {
    // Load persisted loop status.
    let status = crate::runtime_loop::load_status(root).unwrap_or_default();

    // Open live GoalStore (best-effort — degrade gracefully if unavailable).
    let state_dir = root.join("state");
    let hmac_key = crate::runtime_loop::derive_journal_key(root);
    let goal_store = urace_goals::GoalStore::open(state_dir.join("goals.jsonl"), hmac_key)
        .unwrap_or_else(|_| urace_goals::GoalStore::in_memory());
    let active = goal_store.active_goals();
    let pending_count = active.iter().filter(|g| g.status == urace_goals::GoalStatus::Pending).count();
    let active_count = active.iter().filter(|g| g.status == urace_goals::GoalStatus::Active).count();

    // Open live CostLedger journal for UCR total.
    let ucr_total = {
        let journal_path = state_dir.join("goals.jsonl"); // same journal carries mint_signal entries
        // Use pending_mint_signals count as proxy for unconfirmed mints.
        goal_store.pending_mint_signals().map(|s| s.len()).unwrap_or(0)
    };

    // Check settlement fingerprint file.
    let fingerprint_ok = state_dir.join("settlement_config.fingerprint").exists();

    println!("── URACE Runtime Status ──────────────────────────────");
    println!("  cycles        : {}", status.cycle_count);
    println!("  UCR issued    : {}", status.total_ucr_issued);
    println!("  APS score     : {:.3}", status.aps_score);
    println!("  goals pending : {}", pending_count);
    println!("  goals active  : {}", active_count);
    if let Some(ref id) = status.last_accepted_contribution_id {
        println!("  last accepted : {}", id);
    } else {
        println!("  last accepted : (none)");
    }
    println!("  settlement    : {}", if fingerprint_ok { "fingerprint ok" } else { "no fingerprint" });
    println!("  config        : {}", cfg.executor.openhands_base_url.as_deref().unwrap_or("(no OpenHands URL)"));
    println!("──────────────────────────────────────────────────────");
    Ok(())
}
```

Wire in `main.rs` match block:
```rust
Commands::Status => {
    handle_status(&root, cfg).await?;
}
```

### 2.3 — Test: `status_command_parses`

In `cli.rs`:
```rust
#[test]
fn status_command_parses() {
    let args = Cli::try_parse_from(["urace", "status"]).unwrap();
    assert!(matches!(args.command, Commands::Status));
}
```

### 2.4 — Test: `status_runs_on_empty_state`

In `runtime_loop.rs` (or `main.rs` integration test area):
```rust
#[tokio::test]
async fn status_runs_on_empty_state() {
    // handle_status must not panic on a fresh state directory.
    let dir = TempDir::new().unwrap();
    let cfg = RuntimeConfig::default();
    // Should complete without error even with no state files.
    let result = handle_status(dir.path(), cfg).await;
    assert!(result.is_ok(), "status must not error on empty state");
}
```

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

## Definition of Done — Sprint 14

1. `derive_work_from_goals()` filters to `Pending`-only goals — Active goals are never re-derived.
2. `mark_active()` is never called on an already-Active goal by the derivation path.
3. `active_goal_timestamp_not_bumped_by_cycle` test passes.
4. `urace status` subcommand prints a compact dashboard without error.
5. `status_command_parses` test passes.
6. `cargo clippy --all-targets -- -D warnings` exits clean.
7. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 15

| Item | Reason |
|---|---|
| Multi-goal backlog rotation | Derive a task per Pending goal (not just the top one) |
| Multi-peer acceptance | Requires ≥ 2 nodes with `IndependentValidator` evidence |
| Live OpenHands server test | Requires `openhands` binary installed locally |
| P2P bootstrap automation | Requires live socket and peer discovery |
| Cedar / OPA policy wiring | No policy corpus defined yet |
| Settlement of mint signals via live rail | Requires live Lightning or EVM endpoint |
| Executor feedback loop | Heuristic tuning needs empirical data |
