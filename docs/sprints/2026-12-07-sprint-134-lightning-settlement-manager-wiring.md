# Sprint 134 — Wire `LightningSettlementAdapter` into `SettlementManager`

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Extend `SettlementManager` to dispatch payments through the persistent `LightningSettlementAdapter` when present, and wire CLI commands for invoice generation and payment.

## Background

`SettlementManager` struct (lines 149–154) has fields for `evm`, `mesh_llm`, and `managed_lightning` but no `lightning_adapter`. Even after Sprint 133 makes `LightningRail` hold a persistent adapter, `SettlementManager.settle()` has no path to call it. The settlement priority chain (lines 332–383) must be extended to include a "Priority 2.5" lightning adapter step, gated by §62z `financial_operations` delegation.

## Changes required

### `urace-settlement/src/settlement_manager.rs`

Add `pub lightning_adapter: Option<Arc<LightningSettlementAdapter>>` field to `SettlementManager`.

In `from_config()`, when `rail_str == "lightning"`: build `LightningSettlementAdapter::new(node_dir)` from config key `lightning_node_dir` (default `.lightning-node`), log `warn!` on failure, store in field.

In `settle()`, after `managed_lightning` check, add Priority 2.5: when `self.lightning_adapter.is_some()`, call `adapter.pay_invoice(recipient)` and return `SettlementResult` with status `"submitted"` or `"error"`.

### `urace/src/cli/cli_settle.rs` (create if missing)

Add `handle_settle_lightning_generate_invoice(amount_sats, description, config)`: builds adapter from `config.settlement.lightning_node_dir`, calls `adapter.create_invoice()`, prints invoice. Apply §62z check (`scope: "settlement"`, delegation: `"financial_operations"`) before adapter call.

Add `handle_settle_lightning_pay(bolt11, config)`: same §62z check, then `adapter.pay_invoice()`.

Wire subcommands `urace settle lightning generate-invoice --amount-sats N --description STR` and `urace settle lightning pay <BOLT11>` in CLI parser.

## Acceptance criteria

```sh
cargo build -p urace-settlement --features lightning
cargo test -p urace-settlement -- test_settlement_manager_routes_to_lightning_adapter
urace settle lightning generate-invoice --amount-sats 1000 --description "test"
# blocked without financial_operations delegation (§62z)
```

## What this closes

`SettlementManager` has no `lightning_adapter` field. Even after Sprint 133 makes `LightningRail` hold a persistent adapter, `SettlementManager.settle()` has no path to call it. The settlement claim requires a code path from the runtime loop through `settle()` to a real payment — this sprint provides that path.

## Dependencies

Sprint 133 (`LightningRail` with adapter persistence).
