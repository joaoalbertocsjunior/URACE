# URACE Sprint 11 — Goal CLI Completeness + Stale Task GC

**Sprint start:** 2026-12-04
**Objective A:** Make goals fully observable and operator-controllable from the CLI. `urace goals list` must show real live data from `GoalStore`; `urace goals create` must let operators add custom goals through the §62z gate.
**Objective B:** Prevent work market bloat. Failed or abandoned tasks must expire after a configurable number of cycles rather than accumulating as zombie items that re-bid indefinitely.

---

## Context: What Sprints 1–10 Delivered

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

**Remaining gaps:**
1. `urace goals list` / `urace goals create` are either stubs or missing — operator cannot inspect or control the goal backlog from the CLI without reading raw JSONL.
2. Failed dispatch leaves `WorkTask` entries in the `WorkMarket` permanently — no expiry, no retry cap; the market fills with zombie tasks over long runs.

---

## Phase 1: Goal CLI Completeness

### 1.1 — Read first

- `crates/urace/src/cli_metrics.rs` — `handle_goals()`, `GoalsArgs` — what subcommands exist today
- `crates/urace-goals/src/goal.rs` — `GoalStore::active_goals()`, `GoalStore::create()`, `Goal` struct fields, `GoalStatus`
- `crates/urace/src/main.rs` — how `Commands::Goals` is dispatched; check whether `handle_goals` reads from a live store or a static state file

### 1.2 — Audit `handle_goals()` current behaviour

Check whether `handle_goals()` in `cli_metrics.rs` reads from the live `GoalStore` journal or just parses `state.json`. If it reads from a static file, it shows stale data. The fix is to open `GoalStore` from the state dir and call `active_goals()` directly.

### 1.3 — Wire `urace goals list` to live `GoalStore`

If not already reading live data, update `handle_goals()` to open the goal store and call `active_goals()`:

```rust
pub async fn handle_goals(root: &Path, args: &GoalsArgs, json_mode: bool) -> Result<()> {
    match &args.cmd {
        GoalsCommands::List => {
            let state_dir = root.join("state");
            let hmac_key = derive_key_for_cli(root); // see note below
            let store = urace_goals::GoalStore::open(
                state_dir.join("goals.jsonl"),
                hmac_key,
            ).unwrap_or_else(|_| urace_goals::GoalStore::in_memory());

            let goals = store.active_goals();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&goals)?);
            } else if goals.is_empty() {
                println!("no active goals");
            } else {
                println!("{:<36} {:<12} {:<8} {}", "id", "scope", "delta", "title");
                println!("{}", "-".repeat(80));
                for g in &goals {
                    println!("{:<36} {:<12} {:<8} {}",
                        g.goal_id, g.scope,
                        g.score_delta.unwrap_or(0),
                        g.title);
                }
            }
        }
        // ... other subcommands
    }
    Ok(())
}
```

**Key derivation for CLI**: `GoalStore::open()` requires an HMAC key. The runtime derives it in `LoopContext::new()` via `derive_journal_key(&root)`. The CLI must use the same derivation so it can read the same journal. Check whether `derive_journal_key` is `pub` or `pub(crate)` and either expose it or add a CLI-accessible wrapper.

### 1.4 — Add `urace goals create` subcommand

Check whether `GoalsArgs` already has a `Create` variant. If not, add it:

In `cli_metrics.rs` or the relevant `GoalsArgs` definition:
```rust
#[derive(Subcommand)]
pub enum GoalsCommands {
    /// List active goals
    List,
    /// Create a new goal (requires authority)
    Create {
        /// Short title
        #[arg(long)]
        title: String,
        /// Scope (e.g. sources, work, testing)
        #[arg(long, default_value = "general")]
        scope: String,
        /// Priority hint [0–10]
        #[arg(long, default_value = "3")]
        priority: i64,
    },
}
```

In `handle_goals()`, handle `GoalsCommands::Create`:
```rust
GoalsCommands::Create { title, scope, priority } => {
    // §62z gate: goal creation is an implementation-scope action.
    // For CLI use, check env-based authority config (same as bootstrap).
    let goal = urace_goals::Goal {
        goal_id: uuid::Uuid::new_v4().to_string(),
        title: title.clone(),
        scope: scope.clone(),
        status: urace_goals::GoalStatus::Active,
        created_at: "0".to_string(),
        completed_at: None,
        score_delta: Some(*priority),
        updated_at_secs: 0,
    };
    store.create(goal)?;
    println!("goal created");
}
```

### 1.5 — Add CLI tests

```rust
#[test]
fn goals_list_parses() {
    let cli = Cli::try_parse_from(["urace", "goals", "list"]).unwrap();
    assert!(matches!(cli.command, Commands::Goals(_)));
}

#[test]
fn goals_create_parses() {
    let cli = Cli::try_parse_from([
        "urace", "goals", "create", "--title", "Test goal", "--scope", "testing"
    ]).unwrap();
    assert!(matches!(cli.command, Commands::Goals(_)));
}
```

---

## Phase 2: Stale Task GC

### 2.1 — Read first

- `crates/urace-work/src/work_market.rs` — `WorkMarket::list_active()`, `pending_task_count()`, `complete_job()`, `pending_tasks: DashMap<String, WorkTask>` — check whether tasks have a `posted_at` timestamp
- `crates/urace/src/runtime_loop.rs` — `dispatch_work()` — look for the existing `complete_job()` calls; understand how tasks stay in the market after failure
- `crates/urace/src/config.rs` — check whether `WorkPolicy` or `RuntimeConfig` has a `max_task_age` field; if not, add one to `AutoGoalsConfig` or a new `WorkConfig`

### 2.2 — Add `max_task_age_cycles` to config

If not already present, add to `AutoGoalsConfig` in `config.rs`:
```rust
/// Number of cycles before a pending task is considered stale and removed.
/// 0 = never expire (default for backwards compatibility).
#[serde(default)]
pub max_task_age_cycles: u64,
```

Default to `0` (no expiry) for backwards compatibility.

### 2.3 — Add `expire_stale_tasks()` to `runtime_loop.rs`

```rust
/// Remove tasks from the work market that have exceeded the configured age.
///
/// `WorkTask::posted_at` is a string timestamp (unix seconds). Tasks older than
/// `config.auto_goals.max_task_age_cycles` cycles are dropped unconditionally.
/// No-op when `max_task_age_cycles == 0`.
async fn expire_stale_tasks(ctx: &Arc<LoopContext>) {
    let max_age = ctx.config.auto_goals.max_task_age_cycles;
    if max_age == 0 {
        return;
    }
    let cycle = ctx.status.lock().await.cycle_count;
    // posted_at is stored as a unix-seconds string; derive a cycle-relative
    // age by comparing against the cycle counter used when the task was posted.
    // Since we store posted_at as a timestamp string, use a simpler heuristic:
    // expire tasks whose posted_at parses to a unix time older than
    // max_age * interval_seconds ago.
    let interval = ctx.config.runtime_workflow.interval_seconds as u64;
    let cutoff_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .saturating_sub(max_age * interval);

    let stale: Vec<String> = ctx.work_market
        .list_active()
        .into_iter()
        .filter(|t| {
            t.posted_at.parse::<u64>().map(|ts| ts < cutoff_secs).unwrap_or(false)
        })
        .map(|t| t.task_id.clone())
        .collect();

    for task_id in &stale {
        // complete_job() decrements active_job_count; remove from pending map.
        ctx.work_market.expire_task(task_id);
        debug!(task_id = %task_id, "stale task expired");
    }

    if !stale.is_empty() {
        debug!(count = stale.len(), "stale task GC complete");
    }
}
```

**Note:** `WorkMarket` may not have an `expire_task()` method. Read `work_market.rs` before writing — if only `complete_job()` exists (which decrements the counter without targeting a specific task), you may need to add `expire_task(task_id: &str)` to `WorkMarket`.

### 2.4 — Add `expire_task()` to `WorkMarket` if missing

```rust
/// Remove a task from the pending map without going through bid/select.
/// Used by the GC path to drop stale tasks that were never bid on.
pub fn expire_task(&self, task_id: &str) {
    self.pending_tasks.remove(task_id);
}
```

### 2.5 — Call `expire_stale_tasks()` in `run_one_cycle()`

At the top of `run_one_cycle()`, before `run_auto_plan`:
```rust
expire_stale_tasks(ctx).await;
```

### 2.6 — Add `stale_tasks_are_expired` test

```rust
#[tokio::test]
async fn stale_tasks_are_expired() {
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.max_task_age_cycles = 1;
    cfg.runtime_workflow.interval_seconds = 1; // 1-second interval → 1-cycle cutoff
    let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));

    // Post a task with a posted_at in the distant past.
    let old_task = WorkTask {
        task_id: "old-task-1".into(),
        required_capabilities: vec![],
        budget_ucr: 0,
        posted_at: "1".into(), // unix epoch — always stale
        poster_peer_id: "daemon".into(),
    };
    ctx.work_market.post_task(old_task, true).unwrap();
    assert_eq!(ctx.work_market.pending_task_count(), 1);

    run_one_cycle(&ctx).await.unwrap();

    assert_eq!(ctx.work_market.pending_task_count(), 0, "stale task must be expired");
}
```

---

## Phase 3: DoD Regression Pass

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

## Definition of Done — Sprint 11

1. `urace goals list` reads from the live `GoalStore` journal and prints real goal data.
2. `urace goals create --title X --scope Y` creates a goal through the §62z-compatible path.
3. `goals_list_parses` and `goals_create_parses` CLI tests pass.
4. `AutoGoalsConfig.max_task_age_cycles` field exists with default `0`.
5. `expire_stale_tasks()` is called each cycle; `WorkMarket::expire_task()` removes targeted tasks.
6. `stale_tasks_are_expired` test passes.
7. All 10 DoD tests pass; all existing integration suites green.
8. `cargo build` — zero errors.

---

## Deferred to Sprint 12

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
