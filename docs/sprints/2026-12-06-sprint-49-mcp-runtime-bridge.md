# Sprint 49 — MCP in-process runtime bridge

**Date:** 2026-12-06  
**Branch:** main

## Goal

Close G8: MCP tools call live `LoopContext` stores instead of returning stubs or
file-read notes.

## Root cause

`McpServerConfig` only accepted a single `goal_store: Option<Arc<GoalStore>>`.
The other three live stores (`CreditLedger`, `AuditLedger`, `WorkMarket`) were
not wired, so four tool handlers returned static stubs.

## Changes

### `urace-mcp/Cargo.toml`

Added `urace-ledger`, `urace-work`, `urace-audit` as dependencies.

### `urace-mcp/src/server.rs`

**New `RuntimeHandle` struct** — the named bridge:
```rust
pub struct RuntimeHandle {
    pub goal_store:     Option<Arc<GoalStore>>,
    pub credit_ledger:  Option<Arc<CreditLedger>>,
    pub audit:          Option<Arc<AuditLedger>>,
    pub work_market:    Option<Arc<WorkMarket>>,
}
```

**`McpServerConfig`** gains `runtime: RuntimeHandle` (default = all `None`).
Existing `goal_store` field retained for backward compat; `router()` merges both.

**`AppState`** gains `runtime: RuntimeHandle`.

**Four tool handlers updated** (stubs → live):

| Tool | Before | After |
|------|--------|-------|
| `get_goals` | `"goal store not wired"` note | `goal_store.active_goals()` |
| `get_work_queue` | empty vec | `work_market.list_active()` mapped to `WorkTaskInfo` |
| `get_settlement_status` | empty vec | `credit_ledger.balance("daemon")` |
| `get_audit_events` | `"audit ledger not wired"` note | `audit.all_events()` capped at 100 |
| `get_status` | file note | `live: true/false` based on handle presence |

### `urace-mcp/src/lib.rs`

Exported `RuntimeHandle`.

### `urace/src/main.rs`

`McpServer::new` now passes full `RuntimeHandle` with all four live Arcs from `LoopContext`.

## Result

12 MCP tests pass, 0 regressions. G8 closed.
