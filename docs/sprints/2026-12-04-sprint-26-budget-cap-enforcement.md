# URACE Sprint 26 — Budget Cap Enforcement

**Sprint start:** 2026-12-04
**Objective:** Give operators a way to cap per-scope spend and enforce it at dispatch time. `budget_caps` is already in `PROTECTED_GOVERNANCE_PATHS` but nothing reads or enforces a file there. This sprint adds: (1) `urace governance set-budget-cap --scope <scope> --limit-ucr <amount>` — writes `state/budget_caps.json`; (2) `urace governance show-budget` — reads and prints current caps; (3) `dispatch_work` loads `state/budget_caps.json` and skips any task whose scope exceeds its cap against the `CostLedger` cumulative total.

---

## Context: What Sprint 25 Left Unfinished

| Gap | Location | Impact |
|---|---|---|
| `budget_caps` in `PROTECTED_GOVERNANCE_PATHS` but never read | `runtime_loop.rs` | Cap declarations are inert; no spend gate exists |
| No CLI to declare a cap | `cli_governance.rs` | Operator has no surface to configure budget limits |

`CostLedger::total_cost_usd()` and `CostLedger::exceeds_budget()` already exist in `urace-cost`. `LoopContext` holds a `cost_ledger: Arc<CostLedger>` field that is usable in `dispatch_work`.

---

## Phase 1: `state/budget_caps.json` schema

A simple JSON object mapping scope → limit in micro-UCR (u64):

```json
{
  "implementation": 500000,
  "settlement": 100000
}
```

Chosen: micro-UCR (1 UCR = 1_000_000 micro-UCR) gives integer precision without floats. `budget_ucr` is already `u64` on `WorkTask`.

---

## Phase 2: `set-budget-cap` and `show-budget` CLI actions

In `handle_governance`:

```rust
"set-budget-cap" => {
    let scope = args.path.as_deref()
        .ok_or_else(|| anyhow::anyhow!("set-budget-cap requires --path <scope>"))?;
    let limit_ucr = args.ttl; // reuse ttl field for limit_ucr; plan adds --limit-ucr in GovernanceArgs

    let state_dir = root.join("state");
    std::fs::create_dir_all(&state_dir)?;
    let caps_path = state_dir.join("budget_caps.json");

    let mut caps: serde_json::Map<String, serde_json::Value> = if caps_path.exists() {
        let raw = std::fs::read_to_string(&caps_path)?;
        serde_json::from_str(&raw).unwrap_or_default()
    } else {
        serde_json::Map::new()
    };

    caps.insert(scope.to_string(), serde_json::json!(limit_ucr));

    let json = serde_json::to_string_pretty(&serde_json::Value::Object(caps))?;
    let tmp = caps_path.with_extension("json.tmp");
    std::fs::write(&tmp, json.as_bytes())?;
    std::fs::rename(&tmp, &caps_path)?;

    if json_mode {
        println!("{}", serde_json::json!({"scope": scope, "limit_ucr": limit_ucr, "file": caps_path.display().to_string()}));
    } else {
        println!("budget cap set: scope={scope} limit={limit_ucr} ucr");
    }
}
"show-budget" => {
    let state_dir = root.join("state");
    let caps_path = state_dir.join("budget_caps.json");
    if !caps_path.exists() {
        if json_mode {
            println!("{}", serde_json::json!({"caps": {}, "note": "no budget_caps.json — run set-budget-cap to configure"}));
        } else {
            println!("No budget caps configured. Run `urace governance set-budget-cap --path <scope> --ttl <limit_ucr>`.");
        }
        return Ok(());
    }
    let raw = std::fs::read_to_string(&caps_path)?;
    let caps: serde_json::Value = serde_json::from_str(&raw)?;
    if json_mode {
        println!("{}", serde_json::json!({"caps": caps}));
    } else {
        println!("Budget caps:");
        if let Some(obj) = caps.as_object() {
            for (scope, limit) in obj {
                println!("  {scope}: {limit} ucr");
            }
        }
    }
}
```

**Note on `--limit-ucr`:** rather than adding a new CLI arg, `--ttl` is reused as the limit value for this sprint (it is a `u64` and `ttl` is documented as "token validity in seconds" — we update the docstring to clarify the dual use). A dedicated `--limit-ucr` flag is straightforward to add later; the data format is unaffected.

---

## Phase 3: Wire budget cap check in `dispatch_work`

After the `GovernanceGuard::check_path` gate and before P2P routing, load `budget_caps.json` and check the cumulative task count for the scope. Because `CostLedger` tracks USD and caps are in micro-UCR, we use a simple task-count proxy: each dispatched task costs at minimum `1` micro-UCR. The cumulative count is read from the work market's completed task count per scope via a helper, or — simpler for this sprint — we use the number of active+completed tasks of that capability as a proxy counter.

**Simpler, shipping approach:** persist a per-scope dispatch counter in `state/dispatch_counts.json` (append-on-dispatch, no deletion). Read it in `dispatch_work`; if `count >= cap`, skip the task with a `warn!`.

```rust
// Load budget caps (best-effort; no caps = no restriction).
let budget_caps: HashMap<String, u64> = {
    let caps_path = ctx.root.join("state").join("budget_caps.json");
    std::fs::read_to_string(&caps_path).ok()
        .and_then(|s| serde_json::from_str::<HashMap<String, u64>>(&s).ok())
        .unwrap_or_default()
};

// Load dispatch counts.
let dispatch_counts_path = ctx.root.join("state").join("dispatch_counts.json");
let mut dispatch_counts: HashMap<String, u64> = std::fs::read_to_string(&dispatch_counts_path).ok()
    .and_then(|s| serde_json::from_str(&s).ok())
    .unwrap_or_default();
```

Then inside the `for task in pending` loop, after the `GovernanceGuard::check_path` block:

```rust
// Budget cap check: reject if this scope has hit its declared limit.
if let Some(&cap) = budget_caps.get(&capability) {
    let count = dispatch_counts.get(&capability).copied().unwrap_or(0);
    if count >= cap {
        warn!(task_id = %task.task_id, capability = %capability, count, cap,
              "budget cap reached for scope — skipping dispatch");
        continue;
    }
}

// Increment dispatch counter for this scope.
*dispatch_counts.entry(capability.clone()).or_insert(0) += 1;
```

After the loop, persist updated counts atomically:

```rust
let counts_json = serde_json::to_string_pretty(&dispatch_counts).unwrap_or_default();
let tmp = dispatch_counts_path.with_extension("json.tmp");
let _ = std::fs::write(&tmp, counts_json.as_bytes())
    .and_then(|_| std::fs::rename(&tmp, &dispatch_counts_path));
```

---

## Phase 4: Update `GovernanceArgs` docstring

```rust
/// Sub-action: issue-token | list-protected-paths | show-keypair | rotate-keypair
///             | show-token | list-migrations | set-budget-cap | show-budget
/// Note: --ttl is reused as the limit value (micro-UCR) for set-budget-cap.
#[arg(default_value = "list-protected-paths")]
pub action: String,
```

---

## Phase 5: Tests

### 5.1 — `set_and_show_budget_cap`

```rust
#[tokio::test]
async fn set_and_show_budget_cap() {
    let dir = TempDir::new().unwrap();
    handle_governance(dir.path(), &GovernanceArgs {
        action: "set-budget-cap".into(), path: Some("implementation".into()), ttl: 1000,
    }, false).await.unwrap();

    let caps_path = dir.path().join("state").join("budget_caps.json");
    assert!(caps_path.exists());
    let raw = std::fs::read_to_string(&caps_path).unwrap();
    let caps: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(caps["implementation"].as_u64(), Some(1000));

    // show-budget must not error.
    handle_governance(dir.path(), &GovernanceArgs {
        action: "show-budget".into(), path: None, ttl: 300,
    }, true).await.unwrap();
}
```

### 5.2 — `show_budget_no_file_returns_ok`

```rust
#[tokio::test]
async fn show_budget_no_file_returns_ok() {
    let dir = TempDir::new().unwrap();
    handle_governance(dir.path(), &GovernanceArgs {
        action: "show-budget".into(), path: None, ttl: 300,
    }, true).await.unwrap();
}
```

### 5.3 — `budget_cap_overwrites_scope`

```rust
#[tokio::test]
async fn budget_cap_overwrites_scope() {
    let dir = TempDir::new().unwrap();
    handle_governance(dir.path(), &GovernanceArgs {
        action: "set-budget-cap".into(), path: Some("settlement".into()), ttl: 500,
    }, false).await.unwrap();
    handle_governance(dir.path(), &GovernanceArgs {
        action: "set-budget-cap".into(), path: Some("settlement".into()), ttl: 999,
    }, false).await.unwrap();

    let raw = std::fs::read_to_string(
        dir.path().join("state").join("budget_caps.json")
    ).unwrap();
    let caps: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(caps["settlement"].as_u64(), Some(999), "second set must overwrite");
}
```

---

## Phase 6: DoD Regression Pass

```sh
cd core
cargo test -p urace -- 2>&1 | grep -E "^running|^test result|FAILED"
cargo build 2>&1 | tail -3
```

---

## Definition of Done — Sprint 26

1. `urace governance set-budget-cap --path <scope> --ttl <limit_ucr>` writes scope → limit to `state/budget_caps.json` atomically.
2. `urace governance show-budget` prints current caps from `state/budget_caps.json`.
3. `dispatch_work` loads `state/budget_caps.json` and `state/dispatch_counts.json`; skips tasks whose scope dispatch count has reached the cap; persists updated counts after the loop.
4. Three new tests pass: `set_and_show_budget_cap`, `show_budget_no_file_returns_ok`, `budget_cap_overwrites_scope`.
5. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 27

| Item | Reason |
|---|---|
| Reset dispatch counter (`urace governance reset-budget-counter --scope <scope>`) | Out of scope for now |
| USD-denominated caps using `CostLedger::total_cost_usd()` | Requires scope-partitioned cost ledger; not yet available |
| `IndependentValidator` attestation from second peer | Design not settled |
| Cedar / OPA policy wiring | No policy corpus defined |
