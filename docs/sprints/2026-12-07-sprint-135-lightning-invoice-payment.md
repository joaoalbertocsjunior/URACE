# Sprint 135 — CLI `urace settle lightning pay` and two-node round-trip test

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Implement the CLI command `urace settle lightning pay <bolt11>` with authority gating and add a two-node round-trip test proving Node A and Node B can exchange payments via ldk-node.

## Background

Sprint 134 wires the settlement path. This sprint provides the operator-facing payment command and the first real test of the full payment cycle. The two-node test uses two `LightningSettlementAdapter` instances on `Network::Regtest`, each in a separate `TempDir`. Node B generates an invoice; Node A pays it; both poll for confirmation.

## Changes required

### `urace/src/cli/cli_settle.rs`

`handle_settle_lightning_pay(bolt11, config)`: applies §62z check (`scope: "settlement"`, `financial_operations` delegation), builds adapter from `config.settlement.lightning_node_dir`, calls `adapter.pay_invoice(bolt11)`, prints `payment_id`, then polls `adapter.check_payment(&payment_id)` every 500ms for up to 30 seconds. Returns `Err(SettlementError::Timeout)` on poll timeout.

### `urace-settlement/tests/lightning_roundtrip.rs` (new file, `#[cfg(feature = "lightning")]`)

Test `lightning_two_node_roundtrip_payment`: create `TempDir` for each node, build two `LightningSettlementAdapter::new_with_network(..., Network::Regtest)` instances. Node B calls `create_invoice(1000, "roundtrip-test")` — assert invoice starts with `lnbc` or `lntb`. Node A calls `pay_invoice(&invoice)` — assert `payment_id` non-empty. Poll `node_a.check_payment(&payment_id)` every 100ms for up to 10 seconds. Assert success.

## Acceptance criteria

```sh
urace settle lightning pay lnbc...   # prints payment_id; polls for success
# without financial_operations delegation: blocked (§62z)
cargo test -p urace-settlement --test lightning_roundtrip -- --ignored
```

## What this closes

No CLI command exposes Lightning payment. Operators cannot initiate or verify a payment without reading code. Without a two-node test, the invoice → payment → confirmation path exists only in unit assertion — not in a runnable flow. This sprint closes both gaps.

## Dependencies

Sprint 134 (Settlement manager wiring).
