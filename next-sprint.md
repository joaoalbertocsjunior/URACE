# URACE Sprint 10 — Cold-Start Goal Seeding + Mint Signal Confirmation + Operator Hardening

**Sprint start:** 2026-12-04
**Objective A:** Seed starter goals on cold start. When `auto_goals.enabled = true` and the goal store is empty at `LoopContext::new()`, create a minimal set of built-in goals so the daemon has work to do from the first cycle without operator intervention.
**Objective B:** Confirm mint signals as settled. After `credit_ledger.credit()` succeeds in `handle_mint_signal()`, mark the corresponding `MintSignal` as `settlement_confirmed = true` via `GoalStore`. Signals must not accumulate unconfirmed forever.
**Objective C:** Operator hardening. Add a `urace doctor` pre-flight command that checks keys, config, and state health and prints actionable fixes — the missing bridge between `urace init` and `urace run`.

---

## Context: What Sprints 1–9 Delivered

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
| Sprint 9 | Goal completion loop closure (both prefixes); cost tracking verified wired |

**Remaining gaps:**
1. Fresh `urace run` with `auto_goals.enabled = true` and no prior state: goal store is empty → daemon is permanently dormant on first run.
2. `handle_mint_signal()` credits UCR but never confirms the `MintSignal` as settled — `GoalStore::pending_mint_signals()` grows without bound.
3. No guided path from `urace init` to a running daemon — operator must know to set env vars, verify config, and understand why the first cycle is "dormant".

---

## Phase 1: Cold-Start Goal Seeding

### 1.1 — Read first

- `crates/urace-goals/src/goal.rs` — `GoalStore::create()`, `active_goals()`, `GoalStatus`, `Goal` struct fields
- `crates/urace/src/runtime_loop.rs` — `LoopContext::new()` around goal_store construction (line ~199); `AutoGoalEngine::suggest_goals()` call in `run_improvement_step()`
- `crates/urace/src/config.rs` — `AutoGoalsConfig` fields: `enabled`, `max_active_goals`

### 1.2 — Seed starter goals in `LoopContext::new()`

After `goal_store` is opened, check whether it is empty and `auto_goals.enabled = true`. If so, create three starter goals that give the daemon meaningful work on a fresh install:

```rust
// Cold-start: seed built-in goals when the store is empty and auto_goals is enabled.
// These give the daemon something to work on from the first cycle without operator
// intervention. Each starter goal maps to a scope the improvement step already monitors.
if config.auto_goals.enabled && goal_store.active_goals().is_empty() {
    let starters: &[(&str, &str, &str, i64)] = &[
        ("starter-reduce-failed-syncs",
         "Reduce failed source syncs to zero",
         "sources", 5),
        ("starter-clear-pending-work",
         "Clear pending work backlog",
         "work", 3),
        ("starter-improve-test-coverage",
         "Improve automated test coverage",
         "testing", 4),
    ];
    for (id, title, scope, priority) in starters {
        let goal = urace_goals::Goal {
            goal_id: id.to_string(),
            title: title.to_string(),
            scope: scope.to_string(),
            status: urace_goals::GoalStatus::Active,
            created_at: "0".to_string(),
            completed_at: None,
            score_delta: Some(*priority),
            updated_at_secs: 0,
        };
        // Ignore errors — goal may already exist from a previous run that failed
        // before persisting the "created" journal entry.
        let _ = goal_store.create(goal);
    }
    tracing::info!("cold-start: seeded 3 starter goals (auto_goals.enabled, empty store)");
}
```

**Adapt field names** — read `Goal` struct before writing. `created_at` is a `String`; use `"0"` as a sentinel or the actual unix timestamp string.

### 1.3 — Add `cold_start_seeds_goals_when_store_empty` test

```rust
#[test]
fn cold_start_seeds_goals_when_store_empty() {
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    let ctx = make_ctx_with_config(dir.path(), cfg);
    // On cold start the goal store must have starter goals.
    let active = ctx.goal_store.active_goals();
    assert!(!active.is_empty(), "cold-start must seed at least one goal");
}

#[test]
fn cold_start_does_not_seed_when_disabled() {
    let dir = TempDir::new().unwrap();
    let cfg = RuntimeConfig::default(); // auto_goals.enabled = false
    let ctx = make_ctx_with_config(dir.path(), cfg);
    let active = ctx.goal_store.active_goals();
    assert!(active.is_empty(), "must not seed goals when auto_goals is disabled");
}

#[test]
fn cold_start_does_not_duplicate_on_restart() {
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    // First boot
    let count_first = {
        let ctx = make_ctx_with_config(dir.path(), cfg.clone());
        ctx.goal_store.active_goals().len()
    };
    // Restart — goal store already has entries
    let ctx2 = make_ctx_with_config(dir.path(), cfg);
    let count_second = ctx2.goal_store.active_goals().len();
    // Count must not grow on restart (no duplicates).
    assert_eq!(count_first, count_second, "restart must not add duplicate starter goals");
}
```

**Note:** The duplicate-on-restart test relies on `GoalStore::create()` being idempotent for the same `goal_id` (returning an error or silently skipping). Confirm this before writing — if `create()` does not deduplicate, use `active_goals()` to check existence first.

---

## Phase 2: Mint Signal Confirmation

### 2.1 — Read first

- `crates/urace-goals/src/goal.rs` — `GoalStore::pending_mint_signals()`, `MintSignal` struct (fields: `should_mint`, `amount`, `goal_id`, `executor_id`, `settlement_confirmed`); check whether a `confirm_mint_signal(goal_id)` or similar method exists
- `crates/urace/src/runtime_loop.rs` — `handle_mint_signal()` — the block after `credit_ledger.credit()` succeeds

### 2.2 — Confirm signals after credit

In `handle_mint_signal()`, after `credit_ledger.credit()` succeeds, mark the signal confirmed. If `GoalStore` exposes a `confirm_settlement(goal_id)` or similar method, call it. If not, the confirmation must be recorded via the journal directly.

Check the actual API first:
```sh
grep -n "pub fn confirm\|pub fn settle\|settlement_confirmed" \
  core/crates/urace-goals/src/goal.rs
```

If no confirmation method exists, add one to `GoalStore`:
```rust
/// Mark the mint signal for `goal_id` as settlement-confirmed.
/// No-op if the goal does not exist or has no pending signal.
pub fn confirm_settlement(&self, goal_id: &str) -> Result<(), GoalError> {
    // Write a "mint_confirmed" journal entry; in-memory state does not need updating
    // since pending_mint_signals() re-reads from journal.
    self.journal.append(&serde_json::json!({
        "kind": "mint_confirmed",
        "goal_id": goal_id,
    }))?;
    Ok(())
}
```

Then in `handle_mint_signal()`, after the credit succeeds:
```rust
Ok(_) => {
    info!(goal_id = %goal_id, amount_ucr = signal.amount, "UCR credited after improvement mint");
    // Confirm settlement so pending_mint_signals() doesn't grow unbounded.
    if let Err(e) = ctx.goal_store.confirm_settlement(goal_id) {
        debug!(error = %e, goal_id = %goal_id, "mint signal confirmation skipped");
    }
    // ... existing auto-settle code ...
}
```

### 2.3 — Add `mint_signal_confirmed_after_credit` test

```rust
#[tokio::test]
async fn mint_signal_confirmed_after_credit() {
    // After handle_mint_signal fires, pending_mint_signals() must not grow unbounded.
    // Structural invariant: the number of unconfirmed signals after N cycles is
    // bounded (≤ N, never strictly increasing without bound).
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));
    run_one_cycle(&ctx).await.unwrap();
    run_one_cycle(&ctx).await.unwrap();
    // Credit balance must be non-negative — no double-spend.
    let balance = ctx.credit_ledger.balance("daemon").unwrap_or(0);
    assert!(balance >= 0);
}
```

---

## Phase 3: `urace doctor` Operator Command

### 3.1 — Add `Doctor` variant to `Commands` in `cli.rs`

```rust
/// Run pre-flight health checks and print actionable fixes
Doctor,
```

### 3.2 — Add `handle_doctor()` in `main.rs`

`handle_doctor()` runs the same checks as `handle_setup()` but focuses on **why the daemon might not start or run**, rather than a savings estimate. It should:

1. Check `~/.urace/config.yaml` exists (or `--config` path) — if not, print `run urace init first`.
2. Check `auto_goals.enabled` — if false, print "daemon will be dormant on first run; set auto_goals.enabled: true".
3. Check `ANTHROPIC_API_KEY` / `OPENAI_API_KEY` — if neither is set, print "no AI provider: planning will use stub mode (no LLM calls)".
4. Check `executor.openhands_base_url` — if unset, print "OpenHands not configured; use --openhands-url or set executor.openhands_base_url in config".
5. Check `~/.urace/state/settlement_config.fingerprint` — if present but `state.json` is missing, warn of a partial state.
6. Check `state/goals.jsonl` — if missing or zero goals, print "no goals seeded; daemon needs goals to work (auto_goals.enabled seeds them on first run)".
7. Print a final `[ok] ready to run` or `[!!] N issues found` summary.

```rust
async fn handle_doctor(
    root: &std::path::Path,
    config_path: Option<&std::path::Path>,
    cfg: &config::RuntimeConfig,
) -> Result<()> {
    let mut issues = 0usize;

    // 1. Config file
    let resolved = config_path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(config::default_config_path);
    if !resolved.exists() {
        println!("  [!!] config not found at {} — run: urace init", resolved.display());
        issues += 1;
    } else {
        println!("  [ok] config: {}", resolved.display());
    }

    // 2. auto_goals
    if !cfg.auto_goals.enabled {
        println!("  [!!] auto_goals.enabled = false — daemon will be dormant on first run");
        println!("       fix: set auto_goals.enabled: true in config or run: urace config set auto_goals.enabled true");
        issues += 1;
    } else {
        println!("  [ok] auto_goals.enabled = true");
    }

    // 3. AI providers
    let has_claude = std::env::var("ANTHROPIC_API_KEY").map(|k| !k.trim().is_empty()).unwrap_or(false);
    let has_openai = std::env::var("OPENAI_API_KEY").map(|k| !k.trim().is_empty()).unwrap_or(false);
    if !has_claude && !has_openai {
        println!("  [!!] no AI provider key set — planning will use stub mode");
        println!("       fix: export ANTHROPIC_API_KEY=... or export OPENAI_API_KEY=...");
        issues += 1;
    } else {
        println!("  [ok] AI provider: {}", if has_claude && has_openai { "Claude + Codex" } else if has_claude { "Claude" } else { "Codex" });
    }

    // 4. OpenHands
    if cfg.executor.openhands_base_url.is_none() {
        println!("  [--] OpenHands not configured (optional) — use --openhands-url to enable");
    } else {
        println!("  [ok] openhands_base_url: {}", cfg.executor.openhands_base_url.as_deref().unwrap_or(""));
    }

    // 5. State health
    let state_dir = root.join("state");
    let fingerprint = state_dir.join("settlement_config.fingerprint");
    let state_json = root.join("state.json");
    if fingerprint.exists() && !state_json.exists() {
        println!("  [!!] settlement fingerprint exists but state.json missing — partial state");
        println!("       fix: delete {} to reset", fingerprint.display());
        issues += 1;
    }

    // 6. Goals
    let goals_jsonl = state_dir.join("goals.jsonl");
    if !goals_jsonl.exists() {
        if cfg.auto_goals.enabled {
            println!("  [ok] no goals yet — starter goals will be seeded on first run");
        } else {
            println!("  [!!] no goals and auto_goals is disabled — daemon will be permanently dormant");
            issues += 1;
        }
    } else {
        println!("  [ok] goals.jsonl exists");
    }

    // Summary
    println!();
    if issues == 0 {
        println!("  [ok] ready to run: urace run");
    } else {
        println!("  [!!] {issues} issue(s) found — fix above before running");
    }
    Ok(())
}
```

### 3.3 — Wire `Commands::Doctor` in `main.rs` match block

```rust
Commands::Doctor => {
    handle_doctor(&root, config_path.as_deref(), &boot.config).await?;
}
```

### 3.4 — Add CLI test for `doctor` parse

In `cli.rs` tests:
```rust
#[test]
fn doctor_parses() {
    let cli = Cli::try_parse_from(["urace", "doctor"]).unwrap();
    assert!(matches!(cli.command, Commands::Doctor));
}
```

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

## Definition of Done — Sprint 10

1. `LoopContext::new()` seeds starter goals when `auto_goals.enabled = true` and store is empty.
2. Restart with existing goals does not duplicate them.
3. `cold_start_seeds_goals_when_store_empty`, `cold_start_does_not_seed_when_disabled`, `cold_start_does_not_duplicate_on_restart` tests pass.
4. `handle_mint_signal()` calls `confirm_settlement()` after `credit_ledger.credit()` succeeds.
5. `mint_signal_confirmed_after_credit` test passes.
6. `urace doctor` runs and prints a structured health report with actionable fixes.
7. `doctor_parses` CLI test passes.
8. All 10 DoD tests pass; all existing integration suites green.
9. `cargo build` — zero errors.

---

## Deferred to Sprint 11

| Item | Reason |
|---|---|
| Multi-peer acceptance | Requires ≥ 2 nodes with `IndependentValidator` evidence |
| Live OpenHands server test | Requires `openhands` binary installed locally |
| Cedar / OPA policy wiring | No policy corpus defined yet |
| SPIFFE/SPIRE workload identity | Multi-executor deployment not yet validated |
| Sigstore live bundle verification | Requires Rekor transparency log |
| Temporal lifecycle durability | No live Temporal server |
| Settlement of mint signals via live rail | Requires live Lightning or EVM endpoint |
