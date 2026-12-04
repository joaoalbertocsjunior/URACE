# URACE Sprint 21 — GovernanceGuard Dispatch Gate + Real Peer Admission

**Sprint start:** 2026-12-04
**Objective:** Two structural security closes deferred from Sprint 20: (1) wire `GovernanceGuard::check_path()` into the per-task dispatch loop so tasks targeting protected governance paths are rejected before execution rather than relying solely on the ledger admission gate; (2) replace the inline `NoOpAdmissionAdapter` in `LoopContext` with `SybilGateAdmissionAdapter` so the `PeerReconciliationGateway` enforces collateral-gated peer admission instead of admitting all peers unconditionally.

---

## Context: What Sprint 20 Left Unfinished

| Gap | Location | Impact |
|---|---|---|
| No `GovernanceGuard` check in task dispatch | `runtime_loop.rs` dispatch loop | Tasks with `scope == "authority"` or `"intent"` are dispatched to executors; the §62z boundary is enforced at ledger admission but not at dispatch |
| `NoOpAdmissionAdapter` in reconciliation gateway | `runtime_loop.rs` `LoopContext::new()` ~line 502 | `PeerReconciliationGateway` admits all peers unconditionally; collateral staking has no effect on reconciliation decisions |

Both fixes are now design-ready: `GovernanceGuard::check_path()` takes the task `scope` string directly; `SybilGateAdmissionAdapter` is a full implementation in `urace-p2p`.

---

## Phase 1: GovernanceGuard check before task dispatch

### 1.1 — Import `GovernanceGuard`

Add to the existing `use urace_authority::` import block in `runtime_loop.rs`:

```rust
use urace_authority::GovernanceGuard;
```

### 1.2 — Insert guard in dispatch loop

In `dispatch_work`, in the `for task in pending` loop, after the `capability` variable is derived and before the `use_p2p` routing decision, add:

```rust
// §62z: reject tasks targeting protected governance paths before any execution.
let now_dispatch_secs = std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .unwrap_or_default()
    .as_secs();
if let Err(e) = GovernanceGuard::check_path(&capability, None, now_dispatch_secs, None) {
    warn!(task_id = %task.task_id, capability = %capability, error = %e,
          "task targets protected governance path — skipping dispatch");
    continue;
}
```

**Why before `use_p2p`:** the routing decision (P2P vs. local) is irrelevant if the path is protected. Blocking before routing prevents both local and P2P execution of governance-path tasks without a human override token.

### 1.3 — Test: `dispatch_skips_protected_scope`

```rust
#[test]
fn governance_guard_blocks_protected_scope() {
    use urace_authority::GovernanceGuard;
    let now = 9999u64;

    // Protected scopes must be blocked without an override token.
    for scope in &["intent", "authority", "acceptance_thresholds", "budget_caps",
                   "kernel_invariants", "quality_floor", "reconciliation_rules"] {
        assert!(
            GovernanceGuard::check_path(scope, None, now, None).is_err(),
            "scope '{scope}' must be blocked"
        );
    }

    // Non-protected scopes must pass.
    for scope in &["implementation", "runtime", "settlement", "objectives", "general"] {
        assert!(
            GovernanceGuard::check_path(scope, None, now, None).is_ok(),
            "scope '{scope}' must be allowed"
        );
    }
}
```

---

## Phase 2: Replace `NoOpAdmissionAdapter` with `SybilGateAdmissionAdapter`

### 2.1 — Add import

Add to the `use urace_p2p::` import block:

```rust
use urace_p2p::peer_admission::SybilGateAdmissionAdapter;
```

### 2.2 — Replace inline no-op struct

In `LoopContext::new()`, replace the entire inline `NoOpAdmissionAdapter` block with:

```rust
// Collateral-gated peer admission; min_collateral_ucr=0 matches pre-live network default.
// Operators can raise the floor via config once staking is active.
let reconciliation_gateway = {
    let recon_engine = urace_governance::ReconciliationEngine::new(0.75);
    Arc::new(urace_governance::PeerReconciliationGateway::new(
        recon_engine,
        Arc::new(SybilGateAdmissionAdapter::new(0)),
    ))
};
```

**Why `min_collateral_ucr = 0`:** the network is pre-live; collateral staking is the economic deterrent (documented known gap), not a hard admission block yet. Zero matches the existing test suite; raising it is an operator config decision, not a code change.

### 2.3 — Test: `sybil_gate_admission_adapter_admits_first_peer`

```rust
#[test]
fn sybil_gate_adapter_admits_new_peer() {
    use urace_p2p::peer_admission::SybilGateAdmissionAdapter;
    use urace_p2p::{PeerAdmissionContract, AdmissionDecision};

    let adapter = SybilGateAdmissionAdapter::new(0);
    let decision = adapter.evaluate("peer-1", "10.0.0.1:4000", 0, 1000);
    assert!(
        matches!(decision, AdmissionDecision::Admitted),
        "new peer with zero collateral minimum must be admitted"
    );
}
```

---

## Phase 3: DoD Regression Pass

```sh
cd core
cargo test -p urace -- 2>&1 | grep -E "^running|^test result|FAILED"
cargo build 2>&1 | tail -3
```

---

## Definition of Done — Sprint 21

1. `GovernanceGuard::check_path(&capability, None, now, None)` is called for every task before the `use_p2p` routing decision in `dispatch_work`; tasks with a protected capability skip with a `warn!`.
2. `governance_guard_blocks_protected_scope` test passes.
3. `NoOpAdmissionAdapter` struct is removed from `LoopContext::new()`; `SybilGateAdmissionAdapter::new(0)` is used instead.
4. `sybil_gate_adapter_admits_new_peer` test passes.
5. All existing tests pass; `cargo build` clean.

---

## Deferred to Sprint 22

| Item | Reason |
|---|---|
| `IndependentValidator` attestation from second peer | Requires attestation wire protocol between peers — design not settled |
| `HumanOverrideToken` path in operator CLI | Needs CLI surface for token issuance before the guard has teeth |
| Cedar / OPA policy wiring | No policy corpus defined |

---

## Archive — Sprint 21 Completed

**Completed:** 2026-12-04  **Commit:** 593bd58

All 5 DoD criteria met. `GovernanceGuard::check_path()` wired before every task dispatch; `SybilGateAdmissionAdapter::new(0)` replaces the inline `NoOpAdmissionAdapter` in `LoopContext`. 162 tests pass.
