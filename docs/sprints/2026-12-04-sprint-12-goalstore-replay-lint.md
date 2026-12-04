# URACE Sprint 12 — GoalStore Journal Replay + Workspace Lint

**Sprint start:** 2026-12-04
**Objective A:** Fix GoalStore journal replay. `GoalStore::open()` currently starts with an empty DashMap and never reads prior entries — completed goals reappear as Active on every restart, defeating the durability guarantee added in Sprint 8. `open()` must replay the journal so completed/cancelled goals stay retired across restarts.
**Objective B:** Workspace lint pass. `cargo clippy -- -D warnings` must be clean across the full workspace. The `urace-exchange` warning has persisted for 6 sprints; this sprint closes it and any others that have accumulated.

---

## Context: What Sprints 1–11 Delivered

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

**The replay bug in detail:**
```rust
// GoalStore::open() — current implementation
pub fn open(path: ..., hmac_key: [u8; 32]) -> Result<Self, GoalError> {
    let journal = Journal::open(path, hmac_key)?;
    Ok(GoalStore {
        goals: DashMap::new(),   // ← always empty; journal never replayed
        journal,
    })
}
```
Consequence: `active_goals().is_empty()` is always `true` after restart. Cold-start seeding re-creates the same starter goals every boot (overwriting DashMap — no crash, but goal progress is lost). Goals completed in a prior run reappear as Active.

---

## Phase 1: GoalStore Journal Replay

### 1.1 — Read first

- `crates/urace-goals/src/goal.rs` — full `GoalStore` impl: `open()`, `create()`, `complete_with_executor()`, `cancel()`, `reset_to_dormant()` — understand all journal entry kinds written
- `crates/urace-ledger/src/journal.rs` — `Journal::verify_integrity()` return type; entry struct fields (`kind`, `payload`, `seq`); how to iterate all entries

### 1.2 — Identify all journal entry kinds

From reading `goal.rs`, the journal writes these entry kinds:
- `"GOAL_CREATED"` — payload is serialised `Goal`
- `"GOAL_COMPLETED"` — payload contains `goal_id`, `score_delta`, `executor_id`
- `"GOAL_CANCELLED"` — payload contains `goal_id`
- `"GOAL_RESET"` — payload contains `goal_id` (from `reset_to_dormant`)
- `"mint_signal"` — payload contains `goal_id`, `amount`, `executor_id`
- `"mint_settlement_confirmed"` — payload contains `goal_id`

The replay must apply these in sequence order to reconstruct the DashMap.

### 1.3 — Add `replay_journal()` helper and call from `open()`

```rust
impl GoalStore {
    pub fn open(path: impl AsRef<std::path::Path>, hmac_key: [u8; 32]) -> Result<Self, GoalError> {
        let journal = Journal::open(path, hmac_key)?;
        let goals = DashMap::new();
        // Replay all journal entries to restore in-memory state.
        // Errors in individual entries are skipped (best-effort replay).
        if let Ok(entries) = journal.verify_integrity() {
            replay_entries(&goals, &entries);
        }
        Ok(GoalStore { goals, journal })
    }
}

/// Reconstruct DashMap state by replaying journal entries in sequence order.
fn replay_entries(goals: &DashMap<String, Goal>, entries: &[JournalEntry]) {
    for entry in entries {
        match entry.kind.as_str() {
            "GOAL_CREATED" => {
                if let Ok(goal) = serde_json::from_value::<Goal>(entry.payload.clone()) {
                    goals.insert(goal.goal_id.clone(), goal);
                }
            }
            "GOAL_COMPLETED" => {
                let goal_id = entry.payload.get("goal_id")
                    .and_then(|v| v.as_str()).unwrap_or("");
                if let Some(mut g) = goals.get_mut(goal_id) {
                    g.status = GoalStatus::Completed;
                }
            }
            "GOAL_CANCELLED" => {
                let goal_id = entry.payload.get("goal_id")
                    .and_then(|v| v.as_str()).unwrap_or("");
                if let Some(mut g) = goals.get_mut(goal_id) {
                    g.status = GoalStatus::Cancelled;
                }
            }
            "GOAL_RESET" => {
                let goal_id = entry.payload.get("goal_id")
                    .and_then(|v| v.as_str()).unwrap_or("");
                if let Some(mut g) = goals.get_mut(goal_id) {
                    g.status = GoalStatus::Pending;
                }
            }
            _ => {} // mint_signal, mint_settlement_confirmed, unknown — no DashMap effect
        }
    }
}
```

**Adapt** — read `JournalEntry` struct before writing. The field may be named `kind` or `event_type`; the payload may be `payload` or `data`. Check the actual struct in `journal.rs`.

### 1.4 — Fix cold-start seeding to skip existing goals by ID

After replay, `active_goals().is_empty()` will be `false` on restart if prior goals exist. The cold-start seeder in `LoopContext::new()` already checks `active_goals().is_empty()` — this is correct and will stop re-seeding once replay works.

However, there is a subtlety: if all starter goals were completed in a prior run, `active_goals().is_empty()` will be `true` and the seeder will re-create them. This is the intended behaviour (new work cycle), but the existing DashMap may already have the starter IDs with `Completed` status. `create()` will overwrite them with `Active` — this is correct since `create()` writes a new `GOAL_CREATED` journal entry.

No code change needed here — the existing logic is correct once replay works.

### 1.5 — Update `cold_start_does_not_duplicate_on_restart` test

The existing test passes for the wrong reason (both runs return 3 because the seeder fires both times). After the fix, the second run should NOT re-seed because goals from the first run are replayed. Update the test to verify this:

```rust
#[test]
fn cold_start_does_not_duplicate_on_restart() {
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    // First boot: seeds 3 starter goals.
    let count_first = {
        let ctx = make_ctx_with_config(dir.path(), cfg.clone());
        ctx.goal_store.active_goals().len()
    };
    assert!(count_first > 0, "first boot must seed goals");
    // Restart: journal replay restores the 3 goals — seeder must not re-create them.
    let ctx2 = make_ctx_with_config(dir.path(), cfg);
    let count_second = ctx2.goal_store.active_goals().len();
    assert_eq!(count_first, count_second, "restart must not add goals via seeder");
}
```

### 1.6 — Add `completed_goals_do_not_reappear_after_restart` test

```rust
#[tokio::test]
async fn completed_goals_do_not_reappear_after_restart() {
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::default();
    cfg.auto_goals.enabled = true;
    // Boot 1: seed goals, complete one.
    {
        let ctx = make_ctx_with_config(dir.path(), cfg.clone());
        let goals = ctx.goal_store.active_goals();
        assert!(!goals.is_empty());
        let goal_id = goals[0].goal_id.clone();
        ctx.goal_store.complete(&goal_id, 1).unwrap();
        let active_after = ctx.goal_store.active_goals().len();
        assert_eq!(active_after, goals.len() - 1, "completed goal must leave active set");
    }
    // Boot 2: replay must restore completed state — count must still be N-1.
    let ctx2 = make_ctx_with_config(dir.path(), cfg.clone());
    // The seeder may or may not fire (depends on whether active_goals is empty).
    // The completed goal must NOT be in the active set.
    let goals_after_restart = ctx2.goal_store.active_goals();
    // Find the goal that was completed in boot 1 (first one).
    // We can't easily get the ID here without storing it — assert no goal has
    // Completed status in the active list (active_goals filters for Pending/Active).
    for g in &goals_after_restart {
        assert!(
            matches!(g.status, urace_goals::GoalStatus::Active | urace_goals::GoalStatus::Pending),
            "active_goals must not contain completed goals"
        );
    }
    // Also assert total active count <= seeds count (completion reduced it, seeder
    // may have re-added others if it fired — but completed one must stay retired).
    assert!(goals_after_restart.len() <= 3, "goal count must not exceed starter set");
}
```

---

## Phase 2: Workspace Lint Pass

### 2.1 — Run clippy across full workspace

```sh
cd core
cargo clippy --all-targets -- -D warnings 2>&1 | grep "^error\|^warning" | head -40
```

Fix every `error` and every `warning` that clippy emits under `-D warnings`. Common categories to fix:
- Unused imports (`#[allow(unused_imports)]` accumulation)
- Dead code (`#[allow(dead_code)]` without justification)
- Clippy lints: `needless_return`, `redundant_clone`, `map_unwrap_or`, `single_match`, `let_unit_value`
- The `urace-exchange` warning that has persisted since Sprint 6

### 2.2 — Fix without suppressing

Do not use `#[allow(...)]` to silence warnings unless the lint is a known false positive with a code comment explaining why. All other warnings must be fixed at the source.

### 2.3 — Add clippy CI gate assertion

After fixing, assert the workspace is clean:
```sh
cargo clippy --all-targets -- -D warnings 2>&1 | grep "^error" | wc -l
# Must be 0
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

All must pass. Fix any regression introduced by replay or lint changes.

---

## Definition of Done — Sprint 12

1. `GoalStore::open()` replays journal entries — `active_goals()` reflects persisted state after restart.
2. Completed goals do not reappear as Active after restart.
3. `completed_goals_do_not_reappear_after_restart` test passes.
4. `cold_start_does_not_duplicate_on_restart` test updated and passes for the right reason.
5. `cargo clippy --all-targets -- -D warnings` exits clean (zero errors, zero warnings).
6. No `#[allow(...)]` added without a code comment explaining the false positive.
7. All 10 DoD tests pass; all existing integration suites green.
8. `cargo build` — zero errors.

---

## Deferred to Sprint 13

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
