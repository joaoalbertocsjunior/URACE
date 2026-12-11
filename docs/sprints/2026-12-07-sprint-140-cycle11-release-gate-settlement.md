# Sprint 140 — Cycle 11 release gate (Settlement)

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Lock Cycle 11 (Settlement) with a CI gate that verifies Lightning and EVM proofs and marks all settlement gaps as closed in `CLAUDE.md`.

## Background

Sprints 133–139 are not in `release-gate.yml`. Without a gate, any of them can regress silently. This sprint adds a `settlement-proof` job and updates `CLAUDE.md` and `docs/SETTLEMENT_LIVE_TEST.md`.

## Changes required

### `.github/workflows/release-gate.yml`

Add `settlement-proof` job after Cycle 10 jobs:

```yaml
settlement-proof:
  name: Settlement Cycle 11 Proof
  runs-on: ubuntu-latest
  steps:
    - uses: actions/checkout@v4
    - uses: dtolnay/rust-toolchain@stable
    - run: cargo build -p urace-settlement --features lightning
    - run: cargo test -p urace-settlement --lib
    - name: Run lightning roundtrip (env-gated)
      env:
        LIGHTNING_TESTNET: "1"
      run: cargo test -p urace-settlement --test lightning_roundtrip -- --ignored
    - run: cargo test -p urace --test settlement_authority_gate
    - run: grep -q "lightning_node_dir" docs/SETTLEMENT_LIVE_TEST.md
```

### `CLAUDE.md`

Document gaps G87–G93 as closed: `LightningRail` persistent adapter (Sprint 133), `SettlementManager` wiring (Sprint 134), CLI payment + authority gating (Sprint 135), two-node Lightning round-trip (Sprint 135), end-to-end ldk-node with ledger (Sprint 136), EVM testnet deployment (Sprint 137), EVM testnet transfer proof (Sprint 138).

### `docs/SETTLEMENT_LIVE_TEST.md`

Add Lightning and EVM runbook sections with exact `cargo test` commands and expected outcomes for the two-node Regtest round-trip and EVM testnet transfer.

## Acceptance criteria

```sh
cargo build -p urace-settlement --features lightning
LIGHTNING_TESTNET=1 cargo test -p urace-settlement --test lightning_roundtrip -- --ignored
cargo test -p urace --test settlement_authority_gate
grep -q "G93" CLAUDE.md
```

## What this closes

Cycle 11 settlement proofs have no CI gate. Sprints 133–139 are not in `release-gate.yml`. Without this sprint, the settlement claim is documented but not enforced — any future change to the settlement dispatch could break the Lightning or EVM paths without CI catching it.

## Dependencies

Sprint 139 (Combined authority gate test).
