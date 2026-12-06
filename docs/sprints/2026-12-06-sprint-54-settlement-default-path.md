# Sprint 54 — Settlement default path + operator guide

**Date:** 2026-12-06  
**Branch:** main

## Goal

An operator who runs URACE without configuring any settlement rail gets a clear,
actionable message instead of silent UCR accumulation. Add a `none-confirmed` explicit
rail and a `urace settle status` CLI command.

## Root cause

Every settlement rail (`managed_lightning`, `evm`, `mesh_llm_passthrough`) requires
external infrastructure. The default is `managed_lightning` which silently falls
through to no-op when `STRIKE_API_KEY`/`VOLTAGE_API_KEY` are absent. UCR accumulates
with no explanation. Operators have no path to see their pending balance or understand
what to do next.

## Phases

### Phase A — none-confirmed rail

Add `SettlementRail::NoneConfirmed` to `urace-settlement/src/settlement_manager.rs`:

- When selected, `maybe_auto_settle()` returns immediately with
  `SettlementResult::Deferred { reason: "no settlement rail configured" }`.
- Emits `RuntimeEvent::SettlementSkipped` with reason string.
- Distinguish from the existing implicit no-op: `NoneConfirmed` is explicit and
  logged at `info!` level every 10 cycles; the old implicit path logs at `debug!`.

### Phase B — urace settle status CLI

New subcommand `urace settle status`:

- Reads `state/settlement_config.fingerprint` and active config.
- Prints current rail name, pending UCR balance from `credit_ledger`, and next steps
  if rail is `NoneConfirmed` or unconfigured.
- Example output:
  ```
  Rail:          none-confirmed
  Pending UCR:   1 420 000 (14.20 UNIT)
  Next step:     Set STRIKE_API_KEY or VOLTAGE_API_KEY and restart to enable Lightning settlement.
  ```

### Phase C — Auto-detect rail on startup

`LoopContext::new`: if `config.settlement.rail` is `managed_lightning` and no API
key env vars are set, downgrade to `NoneConfirmed` and emit `tracing::warn!`:
```
no Lightning API key found — settlement rail set to none-confirmed; UCR will accumulate
```

## Falsifiable success criterion

```sh
# No env vars set, no config
urace run --cycles 5
# logs "settlement rail: none-confirmed" every 10 cycles

urace settle status
# prints pending balance + next step instructions
```

## Result

Build passes. 55 settlement tests pass (4 new `none_confirmed` tests). Full workspace: all suites green.

## Changes delivered

### `urace-settlement/src/lib.rs`
Added `SettlementRail::NoneConfirmed` variant with `#[serde(rename = "none-confirmed")]`.

### `urace-settlement/src/settlement_manager.rs`
- `validate()`: added `"none-confirmed"` to valid rails.
- `auto_detect()`: now returns `SettlementRail::NoneConfirmed` (not `None`) when no credentials found.
- `from_config()`: maps `"none-confirmed"` → `SettlementRail::NoneConfirmed`.
- `settle()`: `NoneConfirmed` path logs at `info!` and returns `status: "none_confirmed"`. `None` path demoted from `warn!` to `debug!`.
- `simulate_settle()`: `NoneConfirmed` mapped to `"none-confirmed"` name; `rail_configured = false`.
- `payment_type()`: returns `"none-confirmed"` for `NoneConfirmed`.
- 3 new tests: `none_confirmed_rail_logs_info_and_returns_none_confirmed_status`, `none_confirmed_from_config`, `simulate_settle_none_confirmed_not_rail_configured`.
- Updated `auto_detect_no_env_falls_back_to_none_confirmed` test.

### `urace/src/cli.rs`
Added `SettleSubcmd::Status` variant and `Option<SettleSubcmd>` field to `SettleArgs`.

### `urace/src/main.rs`
- `handle_settle()`: dispatches to `handle_settle_status()` when `cmd = Some(Status)`.
- `handle_settle_status()`: new function — reads credit ledger balance via `CreditLedger::open`, prints rail name, pending UCR, fingerprint status, and next-step guide when rail is None/NoneConfirmed.

### `urace/src/runtime_loop/mod.rs`
- After `SettlementManager::auto_detect()`, emits `warn!` when rail is `NoneConfirmed`: "no Lightning API key found — settlement rail set to none-confirmed".
- First-run gate updated to skip the ack requirement for `NoneConfirmed` (same as `None`).

## Status

- [x] Phase A: NoneConfirmed rail
- [x] Phase B: urace settle status
- [x] Phase C: auto-detect on startup
- [x] `cargo test` clean
