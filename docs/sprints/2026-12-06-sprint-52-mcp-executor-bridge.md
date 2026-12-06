# Sprint 52 — MCP executor bridge

**Date:** 2026-12-06  
**Branch:** main

## Goal

Close the MCP read-only gap: `RuntimeHandle` gains an `executor_handle` field so MCP
tools can invoke the executor pool directly, completing the
GitHub webhook → goal creation → executor invocation path.

## Root cause

Sprint 49 (`RuntimeHandle`) exposed `goal_store`, `credit_ledger`, `audit`, and
`work_market` to MCP tools but omitted the executor pool. MCP tools can read state
but cannot trigger execution — the autonomous path is broken at the last step.

## Phases

### Phase A — Add executor_handle to RuntimeHandle

**`urace-mcp/src/server.rs`:**
```rust
pub struct RuntimeHandle {
    pub goal_store: ...,
    pub credit_ledger: ...,
    pub audit: ...,
    pub work_market: ...,
    pub executor_pool: Option<Arc<std::sync::Mutex<ExecutorPool>>>,  // new
}
```

**`urace/src/main.rs`:** populate `executor_pool` field when constructing
`RuntimeHandle` from `LoopContext`.

### Phase B — execute_task MCP tool

Add `execute_task` to `urace-mcp/src/tools.rs`:

- Input: `{ goal_id: String, payload: String }`
- Authority check: scope `"implementation"` via `authority_scope_for_tool()`
- §62z gate: `authority_resolve()` before invoking the pool
- Invokes `executor_pool.lock().submit(task)` and returns task ID
- Outcome: `AUTONOMOUSLY_AUTHORIZED` → task submitted; `DENIED` → 403 error body

### Phase C — Webhook → executor end-to-end test

Add `urace-mcp/tests/webhook_execute.rs`:

1. Spin MCP server with a mock executor that records submitted tasks.
2. POST a GitHub `push` webhook payload.
3. Assert: goal created in `goal_store`.
4. Assert: `execute_task` tool call with that `goal_id` succeeds.
5. Assert: mock executor received the task.

## Falsifiable success criterion

```sh
cargo test -p urace-mcp -- webhook_execute
# passes: goal created → task submitted to executor
```

## Result

Build passes. 0 test regressions. Full workspace: all suites green.

## Changes delivered

### `urace-mcp/Cargo.toml`
Added `urace-executor` dependency; `tempfile` and `tokio` to dev-dependencies.

### `urace-mcp/src/server.rs`
- `RuntimeHandle`: new `executor_pool: Option<Arc<std::sync::Mutex<ExecutorPool>>>` field.
- `Debug` impl updated to include `executor_pool`.
- `dispatch_tool`: new `"execute_task"` arm — builds `ExecutionRequest` from `goal_id`/`payload`, submits to pool, returns JSON result with `status`/`goal_id`/`output`; returns `error` if pool not wired.

### `urace-mcp/src/tools.rs`
- `execute_task` tool registered (mutating, scope `implementation`).
- `is_qualifying_mcp_tool`: added `"execute_task"`.
- `authority_scope_for_tool`: maps `"execute_task"` → `"implementation"`.
- Tool count test updated: 19 → 20.
- 2 new scope/qualifying tests.

### `urace/src/main.rs`
`RuntimeHandle` construction populates `executor_pool: Some(Arc::clone(&ctx.executor_pool))`.

### `urace-mcp/tests/webhook_execute.rs` (new)
3 E2E tests:
- `webhook_push_creates_goal` — POST push webhook → goal in GoalStore
- `execute_task_submits_to_executor_pool` — tool call → pool submits → result returned
- `execute_task_denied_without_executor_pool` — no pool wired → error body returned

## Status

- [x] Phase A: executor_handle in RuntimeHandle
- [x] Phase B: execute_task MCP tool with §62z gate
- [x] Phase C: webhook → executor E2E test
- [x] `cargo test` clean
