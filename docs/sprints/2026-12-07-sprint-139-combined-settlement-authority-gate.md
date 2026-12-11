# Sprint 139 — Combined §62z + settlement integration test

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Prove end-to-end that settlement dispatch is correctly authority-gated (§62z) by testing both the happy path (with valid `financial_operations` delegation) and the denial path (without delegation).

## Background

§62z gate: scope `"settlement"`, required delegation `"financial_operations"`, enforced at CLI and runtime loop dispatch. `SettlementManager` with `lightning_adapter` is now wired (Sprint 134). The two paths — authority check and settlement dispatch — have been tested in isolation but never in a combined adversarial sequence.

## Changes required

### `urace/tests/settlement_authority_gate.rs` (new file)

Test `settlement_payment_requires_financial_operations_delegation`:

1. Build `AuthorityConfig` with mock token validator that allows `financial_operations` on first call and denies on second.
2. Assert `resolve_with_config(&authority_config, &Objective { scope: "settlement", delegations_required: ["financial_operations"] })` returns `Ok` on first call.
3. Assert same call returns `Err` when validator is configured to deny.

Test `settlement_manager_dispatch_with_lightning_adapter`:

1. Build `SettlementManager::from_config()` with `settlement_rail = "lightning"` and `lightning_node_dir = ".test-lightning"`.
2. Assert `manager.lightning_adapter.is_some()`.

## Acceptance criteria

```sh
cargo test -p urace --test settlement_authority_gate
# both tests pass
```

Authority denial returns `DENIED` or `REQUIRES_AUTHORITATIVE_DECISION` outcome (never `AUTONOMOUSLY_AUTHORIZED`). `SettlementManager` builds with `lightning_adapter` when rail is `"lightning"`.

## What this closes

§62z gate and settlement gate have been tested in isolation. No test attempts a combined adversarial sequence: bypass §62z AND substitute a settlement rail in the same flow. Without this test, a refactor of the authority check or the settlement dispatch could leave one gate intact while silently disabling the other.

## Dependencies

Sprint 134 (Settlement manager wiring). `urace_authority::{resolve_with_config, Objective, AuthorityConfig}` must be importable from `urace` integration tests.
