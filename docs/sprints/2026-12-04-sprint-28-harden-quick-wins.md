# URACE Sprint 28 — Harden + Quick Wins

**Sprint start:** 2026-12-04
**Objective:** Close three invariant violations the codebase claims are already fixed and ship five independent quick-wins deferred from prior sprints. All items are surgical (≤ 20 lines each) with no design questions.

---

## Context: What Sprint 27 Left Unfinished

Sprint 27 proved the execution loop. Sprint 28 hardens what that loop now runs:

| Gap | File | Lines | Type |
|---|---|---|---|
| Settlement denial is silent — no audit event | `runtime_loop.rs:1922` | ~8 | Invariant violation |
| Mint confirmation demoted to `debug!` | `runtime_loop.rs:1897` | ~3 | Invariant violation |
| MCP scope fallback `unwrap_or("implementation")` | `server.rs:337` | ~3 | Invariant violation |
| Zero-budget tasks accepted | `work_market.rs:147,189` | ~2 | Financial accuracy |
| Stub planner silent mint suppression | `runtime_loop.rs:1824` | ~5 | Observability |
| `reset-budget-counter` CLI missing | `cli_governance.rs` | ~20 | Sprint 26 defer |

---

## Phase 1: Add `SettlementDenied` and `GoalReset` to `AuditKind`

In `urace-audit-types/src/kinds.rs`, add two variants to the `Settlement` and `Goals` sections:

```rust
// Goals
GoalCreated,
GoalCompleted,
GoalCancelled,
GoalReset,          // ← new: stuck-goal recovery reset to Pending
MintTriggered,
// Settlement
SettlementInitiated,
SettlementCompleted,
SettlementFailed,
SettlementDenied,   // ← new: §62z gate blocked settlement
```

---

## Phase 2: Fix settlement denial — record audit event, distinguish outcome strings

At `runtime_loop.rs:1922`, replace the single `warn!` with an explicit `match` that:
- Records a `SettlementDenied` audit event carrying `goal_id`, `outcome_str`, and `gate`
- Uses distinct strings `"denied"` / `"unresolved"` / `"requires_authoritative_decision"` rather than `{:?}` serialisation

```rust
if !matches!(settlement_auth.outcome, urace_types::AuthorityOutcome::AutonomouslyAuthorized) {
    let outcome_str = match settlement_auth.outcome {
        urace_types::AuthorityOutcome::Denied => "denied",
        urace_types::AuthorityOutcome::Unresolved => "unresolved",
        _ => "requires_authoritative_decision",
    };
    warn!(
        goal_id = %goal_id,
        outcome = %outcome_str,
        gate = %settlement_auth.gate,
        "settlement blocked by §62z authority gate"
    );
    let evt = AuditEvent::new(
        AuditKind::SettlementDenied,
        "daemon",
        serde_json::json!({
            "goal_id": goal_id,
            "outcome": outcome_str,
            "gate": settlement_auth.gate,
        }),
    );
    if let Err(e) = ctx.audit.record(evt) {
        warn!(error = %e, "audit record error for settlement denial");
    }
}
```

---

## Phase 3: Fix mint confirmation swallowed

At `runtime_loop.rs:1897`, promote the error to `warn!` and skip settlement when confirmation fails (double-mint vector):

```rust
if let Err(e) = ctx.goal_store.confirm_settlement(goal_id) {
    warn!(error = %e, goal_id = %goal_id, "mint signal confirmation failed — skipping settlement to prevent double-mint");
    return;  // skip maybe_auto_settle for this goal
}
```

---

## Phase 4: Fix MCP scope fallback

At `server.rs:337`, reject tools with no registered scope instead of silently widening to `"implementation"`:

```rust
let scope = match authority_scope_for_tool(&params.name) {
    Some(s) => s,
    None => {
        let err = JsonRpcError::new(request.id, -32602,
            format!("tool '{}' has no registered §62z scope — add it to authority_scope_for_tool()", params.name));
        return (StatusCode::BAD_REQUEST, Json(serde_json::to_value(err).unwrap()));
    }
};
```

---

## Phase 5: Zero-budget task validation

In `work_market.rs` lines 147 and 189, change `< 0` to `<= 0`:

```rust
// Before:
if task.budget_ucr < 0 {
    return Err(WorkError::InvalidTask { reason: "budget_ucr must be >= 0" });
}
// After:
if task.budget_ucr <= 0 {
    return Err(WorkError::InvalidTask { reason: "budget_ucr must be > 0" });
}
```

**Note:** `WorkPolicy::max_budget_ucr = 0` for the daemon's internal work market (sync tasks carry no monetary budget). These tasks bypass `post_task` via `authority_checked: true`. The `post_task_governed` path, used by external bidders, enforces the budget floor. Update the reason string to reflect the new semantics.

Wait — the daemon itself posts tasks with `budget_ucr: 0` via `post_task(task, true)`. Changing `< 0` to `<= 0` would break those internal posts. The validation at lines 147/189 applies to both paths. The correct fix is narrower: apply the `<= 0` guard only in `post_task_governed` (the external bidder path), not in `post_task` (the internal path). Both paths share the same guard currently — split them.

Revised approach: add a stricter guard only inside `post_task_governed`:

```rust
// In post_task_governed only (external bidder path):
if task.budget_ucr <= 0 {
    return Err(WorkError::InvalidTask { reason: "budget_ucr must be > 0 for governed tasks" });
}
```

Leave `post_task` with the existing `< 0` guard for internal daemon use.

---

## Phase 6: Stub planner warn + counter

At `runtime_loop.rs:1824`, promote `debug!` to `warn!`. Add `stub_mint_suppressed_total` to `LoopStatus` and increment it via the context.

Add to `LoopStatus`:
```rust
#[serde(default)]
pub stub_mint_suppressed_total: u64,
```

Add to `LoopContext`:
```rust
pub stub_mint_suppressed_total: Arc<std::sync::atomic::AtomicU64>,
```

In `advance_goal_from_task`:
```rust
if !real_work {
    ctx.stub_mint_suppressed_total.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    warn!(goal_id = %goal_id, "stub planner active — mint suppressed (no real AI work performed)");
    return;
}
```

In the status-save block (after line 770):
```rust
status.stub_mint_suppressed_total = ctx.stub_mint_suppressed_total
    .load(std::sync::atomic::Ordering::Relaxed);
```

---

## Phase 7: `reset-budget-counter` CLI

In `cli_governance.rs`, add `"reset-budget-counter"` to `handle_governance`:

```rust
"reset-budget-counter" => {
    let scope = args.path.as_deref()
        .ok_or_else(|| anyhow::anyhow!("reset-budget-counter requires --path <scope>"))?;
    let counts_path = root.join("state").join("dispatch_counts.json");
    let mut counts: serde_json::Map<String, serde_json::Value> = if counts_path.exists() {
        let raw = std::fs::read_to_string(&counts_path)?;
        serde_json::from_str(&raw).unwrap_or_default()
    } else {
        serde_json::Map::new()
    };
    counts.remove(scope);
    let json = serde_json::to_string_pretty(&serde_json::Value::Object(counts))?;
    let tmp = counts_path.with_extension("json.tmp");
    std::fs::write(&tmp, json.as_bytes())?;
    std::fs::rename(&tmp, &counts_path)?;
    if json_mode {
        println!("{}", serde_json::json!({"scope": scope, "reset": true}));
    } else {
        println!("dispatch counter reset for scope: {scope}");
    }
}
```

Update docstring to include `reset-budget-counter`.

---

## Phase 8: Fix `GoalReset` audit kind (TODO at runtime_loop.rs:2225)

Replace `AuditKind::GoalCreated` with `AuditKind::GoalReset` at the stuck-goal recovery site.

---

## Phase 9: Tests

- `settlement_denial_records_audit_event`: force a denial, assert `SettlementDenied` event in audit ledger
- `mint_confirmation_failure_skips_settlement`: mock `confirm_settlement` failure, assert `maybe_auto_settle` not reached
- `mcp_unknown_tool_scope_returns_error`: call a tool not in `authority_scope_for_tool`, assert 400
- `governed_task_zero_budget_rejected`: post via `post_task_governed` with `budget_ucr: 0`, assert `InvalidTask`
- `reset_budget_counter_clears_scope`: set a counter, reset it, assert entry removed from JSON

---

## Definition of Done — Sprint 28

1. `SettlementDenied` and `GoalReset` are `AuditKind` variants; serialise as `"settlement_denied"` / `"goal_reset"`.
2. Settlement denial records `SettlementDenied` audit event with `outcome` as plain string; test passes.
3. `confirm_settlement` failure logs `warn!` and returns early; test passes.
4. Unknown MCP tool scope returns HTTP 400 instead of routing to `"implementation"`; test passes.
5. `post_task_governed` rejects `budget_ucr <= 0`; `post_task` (internal) still accepts 0; test passes.
6. Stub planner suppression logs `warn!`, increments `stub_mint_suppressed_total` on `LoopContext`; visible in `LoopStatus`.
7. `reset-budget-counter --path <scope>` removes entry from `dispatch_counts.json`; test passes.
8. `GoalReset` audit kind used at stuck-goal recovery site (line ~2225); TODO comment removed.
9. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 29

Lifecycle failure handlers (5 of 6 dead code), `Rejected` goal state, `gc_stale_candidates`.
