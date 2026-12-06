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

## Status

- [ ] Phase A: executor_handle in RuntimeHandle
- [ ] Phase B: execute_task MCP tool with §62z gate
- [ ] Phase C: webhook → executor E2E test
- [ ] `cargo test` clean
