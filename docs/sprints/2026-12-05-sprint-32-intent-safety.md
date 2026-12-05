# URACE Sprint 32 — Intent Safety + Planner Authority

**Sprint start:** TBD (after Sprint 31)
**Objective:** Close the unbound AI planning gap. The AI auto-planner currently operates outside §62z — it can generate any task, post it to the work market, and have it dispatched without intent validation. This sprint makes planning a first-class governed operation.

---

## Context: The Gap

`ClaudeAutoPlanner` and `AnyPlanner` call an LLM API and receive a JSON array of tasks. Those tasks are posted via `ctx.work_market.post_task(task, bypass_budget=true)` with no content validation. §62z fires at dispatch time against the `capability` path — not against the semantic content of the task. `active_intent_revision` in `AcceptedProductState` is a free string, never compared to anything.

The result: the AI planner is an ungated authority escalation surface. A prompt injection in a goal title, a malformed API response, or a future model capability change could cause the system to execute arbitrary work.

Design is specified in `docs/sprints/2026-12-05-sprint-31-design-p2p-policy-intent.md` §Design 5.

---

## Phase 1: `IntentCorpus` type + `state/intent.json`

New file: `core/crates/urace/src/intent.rs`

```rust
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IntentCorpus {
    pub revision: String,              // SHA-256 of file content, set by set-intent CLI
    pub allowed_scopes: Vec<String>,
    pub forbidden_scopes: Vec<String>,
    pub allowed_goal_prefixes: Vec<String>,
    pub forbidden_keywords: Vec<String>,
    pub max_concurrent_ai_goals: usize,
    pub require_human_approval_for_new_scope: bool,
}

#[derive(Debug)]
pub enum IntentViolation {
    ForbiddenScope { scope: String },
    ForbiddenKeyword { keyword: String },
    NewScopeRequiresApproval { scope: String },
    ConcurrentGoalCapExceeded { cap: usize },
}

impl IntentCorpus {
    pub fn load(root: &Path) -> Self { /* read state/intent.json or return Default */ }
    pub fn revision_hash(content: &str) -> String { /* SHA-256 hex */ }
    pub fn validate_task(&self, task: &WorkTask, active_scopes: &[String]) -> Result<(), IntentViolation>;
}
```

Add `intent: Arc<IntentCorpus>` to `LoopContext`. Load in `LoopContext::new()`.

---

## Phase 2: Planner constraint in system prompt

In `urace-work/src/planner.rs`, `ClaudeAutoPlanner::call_claude_api`:
- Accept an `intent_json: Option<&str>` parameter
- If `Some`, prepend to system prompt:
  ```
  Operator-defined intent (you must respect this):
  <intent>{intent_json}</intent>
  Only generate tasks within allowed_scopes. Never use forbidden_keywords.
  ```

`AnyPlanner::maybe_plan` and `compound_plan` gain an `intent_json: Option<&str>` parameter, passed through to `ClaudeAutoPlanner`. `run_auto_plan` in `runtime_loop.rs` serialises `ctx.intent` and passes it.

---

## Phase 3: Task-level authority gate in `run_auto_plan`

In `runtime_loop.rs`, `run_auto_plan`, replace:
```rust
let _ = ctx.work_market.post_task(task, true);
```
with:
```rust
let active_scopes: Vec<String> = ctx.work_market.list_active()
    .iter().flat_map(|t| t.required_capabilities.clone()).collect();

match ctx.intent.validate_task(&task, &active_scopes) {
    Ok(()) => {
        let evt = AuditEvent::new(AuditKind::PlannerTaskProposed,
            "daemon", serde_json::json!({
                "task_id": task.task_id, "scope": capability, "source": planner_source
            }));
        let _ = ctx.audit.record(evt);
        let _ = ctx.work_market.post_task(task, true);
    }
    Err(v) => {
        warn!(task_id = %task.task_id, violation = ?v, "planner task rejected by intent corpus");
        append_intent_violation(ctx, &task, &v).await;
    }
}
```

`append_intent_violation` appends to `state/intent_violations.jsonl` (same pattern as `quarantine_log.jsonl`).

---

## Phase 4: `active_intent_revision` binding

In `LoopContext::new()`, after loading `IntentCorpus`:
- Read raw `state/intent.json` bytes
- Compute `IntentCorpus::revision_hash(&raw)`
- If `accepted_state.snapshot().active_intent_revision` is non-empty and ≠ computed hash:
  - `warn!` that intent document changed since last accepted state
  - Set `ctx.intent_mismatch = true`

In `run_auto_plan`: if `ctx.intent_mismatch` is true, skip planning and log at WARN:
```
intent document changed since last accepted state — planning suspended until 
operator runs `urace governance set-intent --acknowledge`
```

---

## Phase 5: Plan cache invalidation on intent change

In `ResultCache`, add `intent_revision: String` to cached entries. On lookup: if stored `intent_revision` ≠ current `ctx.intent.revision` → treat as cache miss.

---

## Phase 6: `set-intent` CLI

New action in `cli_governance.rs`:

```
urace governance set-intent --file <path>
```

- Reads the JSON file, validates it deserialises as `IntentCorpus`
- Computes SHA-256 hash → sets `revision` field
- Atomically writes to `state/intent.json`
- Writes `intent_revision` acknowledgment file: `state/intent_acknowledged`
- Clears `intent_mismatch` flag on next daemon cycle

```
urace governance set-intent --acknowledge
```

- Writes `state/intent_acknowledged` with current hash
- Does not modify `state/intent.json`

Both require a valid governance token for the `"intent"` path (already protected in `GovernanceGuard`).

---

## New AuditKind entries

Add to `urace-audit-types/src/kinds.rs`:
```rust
// Planning
PlannerTaskProposed,    // AI-generated task passed intent validation, about to be posted
PlannerTaskRejected,    // AI-generated task blocked by intent corpus
IntentMismatch,         // intent document hash changed since last accepted state
```

---

## Definition of Done

1. `state/intent.json` loads on startup; `Default` (permissive) used when absent.
2. Every AI-generated task is validated before posting; violations go to `state/intent_violations.jsonl`.
3. Claude system prompt includes intent corpus when file is present.
4. `active_intent_revision` = SHA-256 of `state/intent.json`; mismatch suspends planning.
5. Plan cache entries carry `intent_revision`; stale entries are evicted on intent change.
6. `set-intent` and `set-intent --acknowledge` CLI actions work and require governance token.
7. `PlannerTaskProposed`, `PlannerTaskRejected`, `IntentMismatch` audit events recorded.
8. `IntentCorpus::Default` is fully permissive (empty allowed/forbidden lists → allow all) so existing deployments without `state/intent.json` are unaffected.
9. All existing tests pass; `cargo build` clean.

---

## What this does NOT close

- The rule-based `AutoGoalEngine` is already bounded (3 hardcoded rules) — no changes needed.
- P2P routing is still a stub — multi-peer attestation is Sprint 33.
- Cedar/OPA policy is still Rust-only — that is Sprint 34.
- Collateral enforcement on by default is Sprint 33.
