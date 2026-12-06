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

## Status

- [ ] Phase A: NoneConfirmed rail
- [ ] Phase B: urace settle status
- [ ] Phase C: auto-detect on startup
- [ ] `cargo test` clean
