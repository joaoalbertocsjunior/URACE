# Sprint 195 — Combined settlement proof: §62z + adversarial

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

A single test file covers the five most critical settlement correctness properties across both rails: (1) Lightning happy path with `financial_operations` delegation → `AutonomouslyAuthorized` → invoice generated. (2) EVM happy path same delegation path → transaction submitted. (3) Lightning denial path — no delegation → `DENIED` → no invoice. (4) Rail substitution attack — tamper `state/settlement_config.fingerprint` → `LoopContext::new()` returns `Err`. (5) Concurrent settlement — 10 Tokio tasks attempt `settle()` simultaneously → exactly one succeeds per cycle, others receive `RateLimited` or queue behind. All five run without env vars (mock-based).

## Background

- `urace/tests/settlement_authority_gate.rs` — existing combined test (Sprint 139/G97); covers happy path + denial, but not EVM, not rail substitution, not concurrent
- `urace-settlement/src/settlement_manager.rs` — `settle()` with §62z gate and fingerprint check
- `urace-settlement/src/config_guard.rs` — `SettlementConfigGuard`; fingerprint mismatch causes `LoopContext::new()` to return `Err`
- `urace-authority/src/authority.rs` — `financial_operations` delegation path

## Changes required

### `urace/tests/settlement_combined_proof.rs`

New test file with five tests. All mock-based using in-process test doubles:

**`lightning_happy_path_authorized`**: Create `Authority` with `financial_operations` delegation; call `SettlementManager::settle()` with lightning rail mock; assert `AutonomouslyAuthorized` and `InvoiceGenerated` result.

**`evm_happy_path_authorized`**: Same delegation; call `settle()` with EVM mock (stubbed `eth_sendRawTransaction`); assert `AutonomouslyAuthorized` and `TxSubmitted` result.

**`lightning_denied_no_delegation`**: Create `Authority` without `financial_operations`; call `settle()` with lightning rail; assert `DENIED` and no invoice created (verify by asserting mock `generate_invoice()` was never called).

**`rail_substitution_fingerprint_abort`**: Write a valid fingerprint to `state/settlement_config.fingerprint`; tamper it by flipping one byte; call `LoopContext::new()` with that config; assert `Err` is returned with a message containing `"fingerprint mismatch"`.

**`concurrent_settlement_one_winner`**: Spawn 10 `tokio::task`s each calling `SettlementManager::settle()` concurrently; collect results; assert exactly one is `Ok` (or whichever represents success), and the rest are `Err(RateLimited)` or `Err(AlreadySettling)`. This tests that the settlement lock prevents double-spend.

## Acceptance criteria

```sh
cargo test -p urace --test settlement_combined_proof
```

## What this closes

G145 — no combined §62z + adversarial proof covers both rails, rail substitution attack, and concurrent settlement; the existing test (Sprint 139) is single-rail and non-adversarial.

## Dependencies

Sprints 191, 193, 194
