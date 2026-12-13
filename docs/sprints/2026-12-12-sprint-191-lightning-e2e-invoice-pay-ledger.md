# Sprint 191 — Lightning invoice → pay → ledger E2E

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

Full end-to-end Lightning settlement proof against the Strike sandbox: generate invoice → pay → poll until confirmed → `CreditLedger::credit()` → balance assertion. Builds on Sprint 190. `pay_live()` polls `check_payment()` every 500ms up to 60 seconds (double the current 30s — testnet latency is higher than mainnet). On confirmation, the settlement amount is credited to the `CreditLedger` with `SettlementSource::Lightning` provenance, and the balance assertion confirms the credit actually landed.

## Background

- `urace-settlement/src/lightning.rs` — `pay_live()` with 30s poll timeout (Sprint 135/G94); needs extension to 60s
- `urace-settlement/tests/lightning_e2e_env_gated.rs` — existing env-gated test (Sprint 136/G95); tests invoice → pay → poll chain but does not assert `CreditLedger` balance
- `urace-ledger/src/credit_ledger.rs` — `CreditLedger::credit()` with `SettlementSource` provenance field
- Strike sandbox: `POST /v1/payment-quotes/lightning/handle` → `POST /v1/payment-quotes/{id}/execute`

## Changes required

### `urace-settlement/src/lightning.rs`

Increase `pay_live()` poll timeout from 30s to 60s. Add a `poll_interval_ms: u64` field to `LightningRail` (default 500) for testability. Document the timeout rationale in a comment: Strike sandbox can take up to 45s on first payment in a session.

### `urace-settlement/tests/lightning_e2e_full.rs`

New test file. Test `lightning_e2e_invoice_pay_ledger_env_gated` marked `#[ignore]`:
```
1. Connect adapter with STRIKE_API_KEY
2. Generate a 1-satoshi invoice via generate_invoice()
3. Pay the invoice via pay_live()
4. Poll check_payment() until Paid or timeout
5. On Paid: call credit_ledger.credit(amount, SettlementSource::Lightning)
6. Assert credit_ledger.balance() == initial_balance + amount
7. Assert the ledger journal contains a row with source == Lightning
```

The test reads `STRIKE_API_KEY` and an optional `STRIKE_RECIPIENT_HANDLE` env var (defaults to a Strike sandbox test handle).

## Acceptance criteria

```sh
# With STRIKE_API_KEY set:
cargo test -p urace-settlement --test lightning_e2e_full -- lightning_e2e_invoice_pay_ledger_env_gated
# Without STRIKE_API_KEY: test is #[ignore]'d and suite passes
cargo test -p urace-settlement --test lightning_e2e_full
```

## What this closes

G141 — the Lightning invoice → pay → ledger credit chain has never been proven on a real testnet; the existing env-gated test (Sprint 136) does not assert the `CreditLedger` balance after settlement.

## Dependencies

Sprint 190
