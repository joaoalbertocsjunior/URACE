# Sprint 136 — End-to-end ldk-node test (env-gated for Regtest)

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Create a comprehensive environment-gated integration test that proves the full flow: invoice generation → payment → `check_payment()` → UCR credit recorded in `CreditLedger`.

## Background

The env gate is `LIGHTNING_TESTNET=1`. Ledger integration uses `CreditLedger.credit(peer_id, amount_ucr, reason, reference_id)` and `balance(peer_id)`. The test combines two `LightningSettlementAdapter` instances (Regtest) with a real `CreditLedger` opened in a `TempDir`.

## Changes required

### `urace-settlement/tests/lightning_e2e_env_gated.rs` (new file)

```rust
fn should_run() -> bool { std::env::var("LIGHTNING_TESTNET").ok() == Some("1".into()) }
```

Test `lightning_e2e_with_credit_ledger` (skips gracefully when not set):

1. Open `CreditLedger` with test HMAC key `[42u8; 32]`.
2. Build Node A and Node B with `LightningSettlementAdapter::new_with_network(..., Network::Regtest)`.
3. Node B: `create_invoice(5000, "e2e-test")`.
4. Record baseline `ledger.balance("daemon")`.
5. Node A: `pay_invoice(&invoice)` → `payment_id`.
6. Poll `node_a.check_payment(&payment_id)` up to 10s.
7. Call `ledger.credit("daemon", 5000, "lightning_payment_success", Some(&payment_id))`.
8. Assert `ledger.balance("daemon") == baseline + 5000`.
9. Assert `entry.amount_ucr == 5000` and `entry.peer_id == "daemon"`.

## Acceptance criteria

```sh
# skips gracefully without flag
cargo test -p urace-settlement --test lightning_e2e_env_gated
# runs full flow with flag
LIGHTNING_TESTNET=1 cargo test -p urace-settlement --test lightning_e2e_env_gated
```

Balance increases by exact payment amount. Journal entry contains correct `payment_id` reference.

## What this closes

Real invoice → real payment → ledger entry has never been tested. The settlement claim requires at least one real payment to have cleared under test conditions and been reflected in the append-only ledger. This test is that proof.

## Dependencies

Sprint 135 (CLI and two-node test). `urace-ledger::CreditLedger` must be importable from `urace-settlement` test.
