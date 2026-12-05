# URACE Sprint 29 — Lifecycle Failure Wiring

**Sprint start:** 2026-12-04
**Objective:** Wire five dead lifecycle failure handlers so each failure mode produces an observable state change — an audit record, a quarantine log entry, a pause flag, or a terminal goal status.

---

## Context: What Sprint 28 Left Unfinished

5 of 6 failure handler actions in `lifecycle_failure.rs` are matched but never executed:

| Mode | Prescribed action | Current state |
|---|---|---|
| `InvalidOutputFailedGate` | `RejectAndRecordNegativeEvidence` | Only logs warn; no audit event |
| `PolicyScopeViolation` | `BlockAndQuarantine` | Not triggered at governance guard failure |
| `BudgetExhaustedOrPaused` | `PauseAwaitingAuthorization` | Not triggered at budget cap gate |
| Stale `PendingCandidate` | GC | Accumulate indefinitely |
| `GoalReset` kind | ✅ Fixed in Sprint 28 | — |

---

## Phase 1: `InvalidOutputFailedGate` → `WorkFailed` audit event

At `runtime_loop.rs:1635`, after the warn in the OpenHands error path, record a `WorkFailed` audit event:

```rust
Ok(Err(e)) => {
    let mode = LifecycleFailureMode::InvalidOutputFailedGate {
        work_id: task.task_id.clone(),
        gate_reason: e.to_string(),
    };
    if let Ok(action) = ctx.failure_handler.prescribe(&mode) {
        warn!(task_id = %task.task_id, ?action, "OpenHands execution failed quality gate");
        if matches!(action, LifecycleFailureAction::RejectAndRecordNegativeEvidence { .. }) {
            let evt = AuditEvent::new(
                AuditKind::WorkFailed,
                "daemon",
                serde_json::json!({
                    "work_id": task.task_id,
                    "reason": "failed_quality_gate",
                    "gate_reason": e.to_string(),
                }),
            );
            if let Err(ae) = ctx.audit.record(evt) {
                warn!(error = %ae, "audit record error for quality gate failure");
            }
        }
    }
}
```

---

## Phase 2: `PolicyScopeViolation` → quarantine log

At `runtime_loop.rs:1264`, when `GovernanceGuard::check_path` returns `Err`, trigger `BlockAndQuarantine` and append to `state/quarantine_log.jsonl`:

```rust
if let Err(e) = GovernanceGuard::check_path(...) {
    let mode = LifecycleFailureMode::PolicyScopeViolation {
        work_id: task.task_id.clone(),
        violation_detail: e.to_string(),
        artifact_hash: None,
    };
    if let Ok(LifecycleFailureAction::BlockAndQuarantine { work_id, .. }) =
        ctx.failure_handler.prescribe(&mode)
    {
        warn!(task_id = %task.task_id, capability = %capability, error = %e,
              "task targets protected governance path — quarantined");
        let entry = serde_json::json!({
            "work_id": work_id,
            "timestamp_secs": now_dispatch_secs,
            "reason": "policy_scope_violation",
            "detail": e.to_string(),
        });
        let quarantine_path = ctx.root.join("state").join("quarantine_log.jsonl");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&quarantine_path) {
            use std::io::Write;
            let _ = writeln!(f, "{}", entry);
        }
    }
    continue;
}
```

---

## Phase 3: `BudgetExhaustedOrPaused` → pause set

Add `paused_work_ids: Arc<std::sync::Mutex<std::collections::HashSet<String>>>` to `LoopContext`.

At the budget cap gate (`runtime_loop.rs:1276`), when a task exceeds its cap:

```rust
if count >= cap {
    let mode = LifecycleFailureMode::BudgetExhaustedOrPaused {
        work_id: task.task_id.clone(),
        budget_remaining_usd: "0".into(),
        reason: urace_executor::PauseReason::BudgetExhausted,
    };
    if let Ok(LifecycleFailureAction::PauseAwaitingAuthorization { work_id }) =
        ctx.failure_handler.prescribe(&mode)
    {
        warn!(task_id = %task.task_id, capability = %capability, count, cap,
              "budget cap reached — task paused awaiting re-authorization");
        if let Ok(mut paused) = ctx.paused_work_ids.lock() {
            paused.insert(work_id);
        }
    }
    continue;
}
```

At the top of the pending loop, skip paused tasks:
```rust
if ctx.paused_work_ids.lock().map_or(false, |p| p.contains(&task.task_id)) {
    continue;
}
```

---

## Phase 4: `Rejected` terminal state + `GoalStore::reject()`

Add `Rejected` to `GoalStatus` in `urace-goals/src/goal.rs`:
```rust
pub enum GoalStatus {
    Pending,
    Active,
    Completed,
    Cancelled,
    Rejected,
}
```

Add `GoalStore::reject()` transition (`Active | Pending` → `Rejected`; terminal states are immutable):
```rust
pub fn reject(&self, goal_id: &str) -> Result<(), GoalError> {
    // ...transition logic...
}
```

Wire: in dispatch_work's `PolicyScopeViolation` path, if the task has a `goal-` prefix, call `ctx.goal_store.reject(goal_id)`.

---

## Phase 5: `gc_stale_candidates` on `AcceptedStateStore`

Add `gc_stale_candidates(max_age_secs: u64)` to `AcceptedStateStore` that removes `PendingCandidate` entries older than `max_age_secs`. Call it from `run_one_cycle` using `config.auto_goals.max_task_age_cycles * config.runtime_workflow.interval_seconds` as the threshold.

---

## Definition of Done

1. `InvalidOutputFailedGate` → `WorkFailed` audit event recorded; test passes.
2. `PolicyScopeViolation` → `state/quarantine_log.jsonl` entry written; test passes.
3. `BudgetExhaustedOrPaused` → `work_id` added to `paused_work_ids`; task skipped next dispatch; test passes.
4. `Rejected` state in `GoalStatus`; `GoalStore::reject()` transitions correctly; test passes.
5. `AcceptedStateStore::gc_stale_candidates()` removes old pending candidates; called from `run_one_cycle`; test passes.
6. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 30

Financial accuracy: scope-partitioned cost ledger, USD-denominated caps.
