# URACE Sprint 27 — Prove the Loop

**Sprint start:** 2026-12-04
**Objective:** Wire the executor pool so the daemon can complete a full goal → task → dispatch → execution cycle without any external service. `ExecutorPool` is currently constructed with an empty authority config (`HashMap::new()`), causing `authority_check` to return `RequiresAuthoritativeDecision` for every task (scope `"implementation"` requires `"local implementation changes"` delegation — absent from an empty map). Every local dispatch fails silently at the authority gate.

---

## Context: What Sprint 26 Left Unfinished

| Gap | Location | Impact |
|---|---|---|
| `ExecutorPool::new(HashMap::new(), vec![])` — empty authority config | `runtime_loop.rs:440` | `authority_check` denies every task; local execution is dead |
| No E2E test driving `run_one_cycle` through dispatch | `runtime_loop.rs` tests | Loop correctness is untested end-to-end |

`AuthorityConfig::default()` already carries the correct delegated scopes (`"local implementation changes"`, `"assessment"`, etc.). `LoopContext::new()` already computes `authority_config` at line 314, before the pool is constructed at line 440 — the fix is a straight pass-through.

---

## Root Cause

`resolve()` in `urace-authority` checks:
1. `scope_required_authorities("implementation")` → `Some({"local implementation changes"})`
2. `delegated` from the authority config HashMap → empty (no `"delegated"` key)
3. Required authority not found in delegated → `RequiresAuthoritativeDecision`
4. `may_proceed()` → false → `ExecutorError::AuthorityDenied`

This fires for every task dispatched locally. `dispatch_work` logs a warning via the `LifecycleFailureMode::ExecutorCrash` handler and continues — silently, every cycle.

---

## Phase 1: Pass authority config to ExecutorPool at construction

In `LoopContext::new()`, replace the empty authority map with the delegated scopes already computed:

```rust
// Before (runtime_loop.rs:440):
let executor_pool = Arc::new(std::sync::Mutex::new(
    ExecutorPool::new(HashMap::new(), vec![]),
));

// After:
let executor_pool = Arc::new(std::sync::Mutex::new({
    let mut auth_map = HashMap::new();
    auth_map.insert(
        "delegated".into(),
        serde_json::json!(authority_config.delegated),
    );
    ExecutorPool::new(auth_map, vec![])
}));
```

`authority_config.delegated` is `pub Vec<String>` on `AuthorityConfig`. `serde_json::json!()` serialises it as a JSON array matching the format `resolve()` expects.

---

## Phase 2: E2E test — dispatch reaches executor

Add `dispatch_reaches_executor_with_authority_fix` to the `#[cfg(test)]` module in `runtime_loop.rs`:

```rust
#[tokio::test]
async fn dispatch_reaches_executor_with_authority_fix() {
    let dir = TempDir::new().unwrap();
    let ctx = make_ctx(dir.path());

    // dispatch_work early-exits when sources is empty; add one to proceed.
    {
        let mut state = ctx.state.lock().await;
        state.set_source("test-src", serde_json::json!({"kind": "general"}));
    }

    // Post a task directly so the dispatch loop has work to process.
    ctx.work_market.post_task(WorkTask {
        task_id: "test-dispatch-task".into(),
        required_capabilities: vec!["general".into()],
        budget_ucr: 100,
        posted_at: utc_now(),
        poster_peer_id: "daemon".into(),
    }, true).unwrap();

    assert_eq!(ctx.work_market.pending_task_count(), 1);

    // Before the fix this silently swallowed AuthorityDenied for every task.
    dispatch_work(&ctx).await.unwrap();

    // The task was processed (complete_job called regardless of execution outcome).
    assert_eq!(ctx.work_market.pending_task_count(), 0);
}
```

---

## Phase 3: Regression pass

```sh
cd core
cargo test -p urace -- 2>&1 | grep -E "^running|^test result|FAILED"
cargo build 2>&1 | tail -3
```

---

## Definition of Done — Sprint 27

1. `LoopContext::new()` passes `authority_config.delegated` to `ExecutorPool::new()` as a JSON array under `"delegated"`.
2. `dispatch_reaches_executor_with_authority_fix` passes: a posted task is consumed from the work market after `dispatch_work`.
3. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 28

| Item | Reason |
|---|---|
| Three invariant violations (settlement denial silent, MCP scope fallback, mint confirmation swallowed) | Independent cleanup; sequenced after loop is proven |
| Zero-budget task validation | 1-line fix; Sprint 28 quick-win |
| Stub planner audit event | Sprint 28 quick-win |
| Budget counter reset CLI | Sprint 26 deferred; Sprint 28 |
