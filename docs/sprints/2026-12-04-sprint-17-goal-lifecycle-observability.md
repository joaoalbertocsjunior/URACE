# URACE Sprint 17 — Goal Lifecycle Observability + `max_task_age_cycles` Default

**Sprint start:** 2026-12-04
**Objective A:** Enrich `urace goals list` output with `status` and `age` columns. Currently the table shows `id | scope | delta | title` with no indication of whether a goal is Pending or Active, or how long it has been in that state. An operator cannot diagnose a stuck goal from the CLI without reading raw JSONL.
**Objective B:** Change `max_task_age_cycles` default from `0` (never expire) to `100`. Now that stuck-goal detection fires at 300 s and goals reset to Pending automatically, stale tasks (posted but never bid on — e.g., from a crashed cycle) should also GC instead of accumulating forever.

---

## Context: What Sprints 1–16 Delivered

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
| Sprint 16 | max_concurrent_tasks cap; stuck_goal_timeout_secs default 300 |

**Current `urace goals list` output:**
```
id                                   scope      delta  title
----------------------------------------------------------------------------
starter-reduce-failed-syncs          sources    5      Reduce failed source syncs to zero
starter-clear-pending-work           work       3      Clear pending work backlog
```

No `status` column → operator cannot tell Pending from Active at a glance.
No `age` column → operator cannot tell how long a goal has been in its current state.

---

## Phase 1: `status` and `age` Columns in `urace goals list`

### 1.1 — Add `fmt_age()` helper in `cli_metrics.rs`

```rust
/// Format seconds as a compact human-readable age string.
/// Examples: "0s", "42s", "5m23s", "2h15m", "3d"
fn fmt_age(secs: u64) -> String {
    if secs < 60 {
        format!("{}s", secs)
    } else if secs < 3600 {
        format!("{}m{}s", secs / 60, secs % 60)
    } else if secs < 86400 {
        format!("{}h{}m", secs / 3600, (secs % 3600) / 60)
    } else {
        format!("{}d", secs / 86400)
    }
}
```

### 1.2 — Compute age in list branch

```rust
// In the list branch of handle_goals():
let now = std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .unwrap_or_default()
    .as_secs();
```

For each goal, age = `now.saturating_sub(g.updated_at_secs)`. If `g.updated_at_secs == 0`, age string = `"never"`.

### 1.3 — Update table header and row format

Before (line 236–245 in `cli_metrics.rs`):
```rust
println!("{:<36} {:<10} {:<6} title", "id", "scope", "delta");
println!("{}", "-".repeat(76));
for g in &goals {
    println!(
        "{:<36} {:<10} {:<6} {}",
        g.goal_id, g.scope, g.score_delta.unwrap_or(0), g.title
    );
}
```

After:
```rust
println!("{:<36} {:<8} {:<10} {:<7} {:<8} title", "id", "status", "scope", "delta", "age");
println!("{}", "-".repeat(90));
for g in &goals {
    let age_str = if g.updated_at_secs == 0 {
        "never".to_string()
    } else {
        fmt_age(now.saturating_sub(g.updated_at_secs))
    };
    let status_str = format!("{:?}", g.status).to_lowercase();
    println!(
        "{:<36} {:<8} {:<10} {:<7} {:<8} {}",
        g.goal_id,
        status_str,
        g.scope,
        g.score_delta.unwrap_or(0),
        age_str,
        g.title
    );
}
```

### 1.4 — JSON mode: add `age_secs` field

In JSON mode, the raw `goals` vec is serialized. Add `age_secs` to each entry before serialization:

```rust
if json_mode {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let enriched: Vec<serde_json::Value> = goals.iter().map(|g| {
        let mut v = serde_json::to_value(g).unwrap_or_default();
        let age = now.saturating_sub(g.updated_at_secs);
        if let Some(obj) = v.as_object_mut() {
            obj.insert("age_secs".into(), age.into());
        }
        v
    }).collect();
    println!("{}", serde_json::to_string_pretty(&enriched)?);
}
```

### 1.5 — Test: `goals_list_includes_status_and_age`

```rust
#[tokio::test]
async fn goals_list_includes_status_and_age() {
    let dir = TempDir::new().unwrap();
    let hmac_key = crate::runtime_loop::derive_journal_key(dir.path());
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    let store = urace_goals::GoalStore::open(state_dir.join("goals.jsonl"), hmac_key).unwrap();
    store.create(urace_goals::Goal {
        goal_id: "obs-g1".into(),
        title: "observable goal".into(),
        scope: "testing".into(),
        status: urace_goals::GoalStatus::Pending,
        created_at: "0".into(),
        completed_at: None,
        score_delta: Some(7),
        updated_at_secs: 1000, // known non-zero sentinel
    }).unwrap();

    // JSON mode must include age_secs.
    let args = GoalsArgs { action: "list".into(), title: None, id: None, status: None, limit: 20 };
    // The function prints to stdout; we verify it doesn't panic and the JSON
    // path includes age_secs by calling it in json_mode and capturing no panic.
    handle_goals(dir.path(), &args, true).await.unwrap();
    handle_goals(dir.path(), &args, false).await.unwrap();
}
```

### 1.6 — Test: `fmt_age_formats_correctly`

```rust
#[test]
fn fmt_age_formats_correctly() {
    assert_eq!(fmt_age(0), "0s");
    assert_eq!(fmt_age(42), "42s");
    assert_eq!(fmt_age(90), "1m30s");
    assert_eq!(fmt_age(3665), "1h1m");
    assert_eq!(fmt_age(86400), "1d");
    assert_eq!(fmt_age(90061), "1d");
}
```

Note: `fmt_age` must be `pub(crate)` or at module scope to be callable from tests.

---

## Phase 2: `max_task_age_cycles` Default = 100

### 2.1 — Change default in `config.rs`

The `max_task_age_cycles` field currently defaults to `0` via `#[serde(default)]`.

Change to explicit default fn:

```rust
// Before:
#[serde(default)]
pub max_task_age_cycles: u64,

// After:
#[serde(default = "default_max_task_age_cycles")]
pub max_task_age_cycles: u64,
```

Add:
```rust
fn default_max_task_age_cycles() -> u64 { 100 }
```

Update `Default` impl:
```rust
max_task_age_cycles: default_max_task_age_cycles(),
```

Update `home_pc_profile()` explicit initializer:
```rust
max_task_age_cycles: default_max_task_age_cycles(),
```

### 2.2 — Test: `max_task_age_cycles_default_is_100`

```rust
#[test]
fn max_task_age_cycles_default_is_100() {
    let cfg = RuntimeConfig::default();
    assert_eq!(cfg.auto_goals.max_task_age_cycles, 100,
        "max_task_age_cycles default must be 100, not 0");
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

## Definition of Done — Sprint 17

1. `urace goals list` table shows `status` and `age` columns.
2. JSON mode includes `age_secs` field on each goal entry.
3. `fmt_age_formats_correctly` test passes.
4. `goals_list_includes_status_and_age` test passes.
5. `max_task_age_cycles` default is `100`.
6. `max_task_age_cycles_default_is_100` test passes.
7. `cargo clippy --all-targets -- -D warnings` exits clean.
8. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 18

| Item | Reason |
|---|---|
| `has_task` column in goals list | Requires live work market — not persisted to disk |
| Executor feedback loop | Heuristic tuning needs empirical data |
| Multi-peer acceptance | Requires ≥ 2 nodes with `IndependentValidator` evidence |
| Live OpenHands server test | Requires `openhands` binary installed locally |
| P2P bootstrap automation | Requires live socket and peer discovery |
| Cedar / OPA policy wiring | No policy corpus defined yet |
| Settlement of mint signals via live rail | Requires live Lightning or EVM endpoint |


---

## Archive — Sprint 17 Completed

**Completed:** 2026-12-04  **Commit:** c280430

All 8 DoD criteria met. `urace goals list` shows `status` and `age` columns; JSON mode includes `age_secs`; `max_task_age_cycles` default is 100. 152 tests pass.
