# URACE Sprint 30 — Financial Accuracy

**Sprint start:** 2026-12-04
**Objective:** Add scope-aware cost tracking to `CostRecord`, expose `total_cost_usd_for_scope()`, and wire USD-denominated per-scope caps in `dispatch_work`.

---

## Context

Dispatch caps today count operations (`dispatch_counts.json` → u64), not dollars. A scope can burn arbitrarily large USD before the count ceiling is hit. Sprint 30 adds a parallel USD-denominated gate that fires when actual cost (from `CostLedger`) crosses a configured threshold.

---

## Phase 1: `scope` field on `CostRecord` + scoped query

In `urace-cost/src/cost_tracker.rs`:

```rust
pub struct CostRecord {
    // ... existing fields ...
    #[serde(default)]
    pub scope: Option<String>,
}
```

Add method to `CostLedger`:
```rust
pub fn total_cost_usd_for_scope(&self, scope: &str) -> Option<f64> {
    let known: Vec<f64> = self
        .records.lock().iter()
        .filter(|r| r.scope.as_deref() == Some(scope))
        .filter_map(|r| r.cost_usd)
        .collect();
    if known.is_empty() { None } else { Some(known.iter().sum()) }
}
```

Update `record_call_with_baseline` signature: add `scope: Option<&str>` as last parameter. Update `record_call` to pass `None`. Update `P2pBorrowParams` to include `scope: Option<String>`.

---

## Phase 2: `budget_usd_caps.json` + USD gate in `dispatch_work`

Load `state/budget_usd_caps.json` (scope → f64 USD ceiling) alongside `budget_caps.json`.

After the dispatch-count check, insert:
```rust
if let Some(&usd_cap) = budget_usd_caps.get(&capability) {
    let spent = ctx.cost_ledger.total_cost_usd_for_scope(&capability).unwrap_or(0.0);
    if spent >= usd_cap {
        let mode = LifecycleFailureMode::BudgetExhaustedOrPaused { ... };
        // same PauseAwaitingAuthorization path as count gate
    }
}
```

Pass `Some(&capability)` as scope to all `record_call_with_baseline` and `record_p2p_borrow` call sites in `dispatch_work`.

---

## Phase 3: `set-budget-usd-cap` CLI

Add `set-budget-usd-cap` action to `cli_governance.rs` that writes scope → f64 to `state/budget_usd_caps.json`. Show USD caps in `show-budget`.

---

## Definition of Done

1. `CostRecord.scope` is `Some(capability)` for all dispatch-path records; existing records with absent field deserialize as `None`.
2. `total_cost_usd_for_scope()` returns correct per-scope sum.
3. Task is paused when scope USD spend ≥ configured cap; uses same `BudgetExhaustedOrPaused` lifecycle path.
4. `set-budget-usd-cap --path <scope> --budget-usd <f64>` writes `budget_usd_caps.json`.
5. `show-budget` includes USD caps section.
6. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 31

Design sprint: P2P multi-peer attestation, IndependentValidator protocol, Cedar/OPA policy corpus, collateral enforcement.
