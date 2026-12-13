# Sprint 194 — Settlement rail selection CLI + web UI

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

`urace settle configure` interactive wizard lets the operator select a settlement rail (lightning/evm/none), enter credentials, and validates connectivity before saving. The web UI `/config` page gains a Settlement section with a rail selector and status indicator (connected/error/unconfigured). Both paths write to the operator config file and trigger a `SettlementConfigGuard` fingerprint update, which requires the operator to acknowledge the change (delete the fingerprint file, as per the existing settlement fingerprint invariant). This gives operators a guided path to enable settlement without editing config files manually.

## Background

- `urace/src/cli_settlement.rs` — `urace settle` subcommands; no `configure` arm
- `urace-settlement/src/config_guard.rs` — `SettlementConfigGuard`; fingerprint written on startup; acknowledged change requires file deletion
- `core/crates/urace-web/src/` — `/config` page; no Settlement section
- `urace-settlement/src/settlement_manager.rs` — `health_check()` added in Sprint 190

## Changes required

### `urace/src/cli_settlement.rs`

Add `configure` subcommand with interactive wizard:
1. Print current rail status (from `health_check()`)
2. Prompt: `Select rail [lightning/evm/none]:` with readline input
3. For `lightning`: prompt for `STRIKE_API_KEY` or `VOLTAGE_API_KEY`; call `connect_testnet()` to validate before saving
4. For `evm`: prompt for `EVM_RPC_URL` and `EVM_CONTRACT_ADDRESS`; call a lightweight `eth_blockNumber` RPC ping to validate
5. For `none`: no credentials needed
6. Write to operator config (TOML) under `[settlement]` section
7. Print: `"Config updated. Settlement fingerprint must be acknowledged: delete state/settlement_config.fingerprint to proceed."`

Do not auto-delete `state/settlement_config.fingerprint` — per the settlement fingerprint invariant.

### `core/crates/urace-web/src/` (config page settlement section)

Add a Settlement section to the `/config` page HTML template with:
- Rail selector: `<select>` with `lightning`, `evm`, `none` options
- Current status badge: green (connected), red (error), grey (unconfigured)
- Credential fields that show/hide based on selected rail
- POST to `/api/config/settlement` which calls `SettlementManager::configure()` and returns new fingerprint status

### `urace/tests/settle_configure.rs`

New test file. Test `settle_configure_sets_rail`: call the settlement configure handler in test mode with rail `"none"`; assert the operator config file contains `rail = "none"` under `[settlement]`; assert no fingerprint auto-deletion occurred.

## Acceptance criteria

```sh
cargo test -p urace --test settle_configure -- settle_configure_sets_rail
```

## What this closes

G144 — there is no operator UI for settlement rail selection; operators must manually edit TOML config and understand the fingerprint invariant without guidance.

## Dependencies

Sprints 191, 193
