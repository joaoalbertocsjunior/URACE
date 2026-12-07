# Running the live settlement test

The live settlement test proves that money moves through a real Lightning API (Strike sandbox).
It is feature-gated and skips silently when credentials are absent, so CI stays green.

## Prerequisites

1. Create a Strike sandbox account at https://dashboard.strike.me (switch to sandbox mode).
2. Generate an API key from the sandbox dashboard.
3. Generate a test BOLT-11 invoice for a small amount (1–10 msat) from the sandbox dashboard.

## Running

```sh
STRIKE_API_KEY=sk_test_... \
STRIKE_TEST_INVOICE=lnbc... \
cargo test -p urace-settlement --features live_settlement_test -- live_lightning_settle_real_api
```

Expected output:
```
test live::live_lightning_settle_real_api ... ok
live settlement tx_hash: Some("...")
```

## CI behaviour

The feature `live_settlement_test` is not compiled in normal CI runs (`cargo test --workspace`).
The test skips silently when `STRIKE_API_KEY` or `STRIKE_TEST_INVOICE` are absent, so it is
safe to run with the feature enabled without credentials.
