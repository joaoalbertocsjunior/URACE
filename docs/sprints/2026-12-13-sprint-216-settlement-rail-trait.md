# Sprint 216 — SettlementRail trait: unify Lightning/EVM/ManagedLightning

**Date:** 2026-12-13
**Cycle:** 25 — DRY/KISS Refactor
**Status:** ✅ Done

## Goal

Create a `RailHandler` trait in `urace-settlement` so each concrete rail (EVM, managed Lightning) can be dispatched through a uniform API instead of `SettlementManager` holding separate optional fields with duplicated `if let Some(ref x) = …` arms.

## What was built

- `RailHandler` trait in `urace-settlement/src/lib.rs`:
  - `fn settle_amount(&self, amount_ucr: i64, recipient: &str, work_ref: &str) -> SettlementResult`
  - `fn rail_name(&self) -> &'static str`
- `impl RailHandler for EvmSettlementAdapter` — delegates to `submit_transfer()`
- `impl RailHandler for ManagedLightningClient` — delegates to `pay_invoice_blocking()`

## Tests

Build verification: `cargo build -p urace-settlement` — zero errors.
