# Sprint 110 — Settlement live test: env-gated real Lightning API proof

**Date:** 2026-12-06
**Status:** 🔲 Planned

## Goal

`settlement_manager_managed_lightning_e2e` (`settlement_manager.rs:731`) proves settlement against a `MockLightningServer`. The settlement claim — "money moves between wallets without a central authority" — requires a proof against a real Lightning API. This sprint adds a feature-gated live test that skips in CI when `STRIKE_API_KEY` is absent and runs against the Strike sandbox when the key is present.

## Background

**Existing mock test** (`settlement_manager.rs:731`):
```rust
fn settlement_manager_managed_lightning_e2e() {
    let guard = start_mock_lightning_server();
    let client = ManagedLightningClient::with_config(
        LightningProvider::Custom,
        format!("http://127.0.0.1:{}", guard.port),
        "test-api-key",
    );
    // ...
    assert!(result.tx_hash.is_some());
}
```

The mock test proves the interface contract — request shape and response handling — but not that a real Lightning provider accepts and completes a payment.

**What exists:**
- `ManagedLightningClient::with_config()` takes `LightningProvider::Custom` with an arbitrary base URL.
- `LightningProvider::Strike` and `LightningProvider::Voltage` use the Strike/Voltage production URLs (`api.strike.me` / `voltageapi.com`).
- `auto_detect()` selects the provider from env vars in priority order: `STRIKE_API_KEY`, `VOLTAGE_API_KEY`, `LIGHTNING_API_KEY`.
- Strike offers a sandbox environment at `api.dev.strike.me`.

## Changes required

### `core/crates/urace-settlement/Cargo.toml`

Add feature flag:
```toml
[features]
live_settlement_test = []
```

### `core/crates/urace-settlement/tests/live_settlement.rs` (new)

```rust
//! Live settlement test — requires STRIKE_API_KEY env var pointing to Strike sandbox.
//! Skip silently when the key is absent.
//!
//! Run: STRIKE_API_KEY=sk_test_... cargo test -p urace-settlement \
//!        --features live_settlement_test -- live_lightning_settle

#[cfg(feature = "live_settlement_test")]
mod live {
    use urace_settlement::managed_lightning::{LightningProvider, ManagedLightningClient};
    use urace_settlement::{SettlementManager, SettlementRail};

    #[test]
    fn live_lightning_settle_real_api() {
        let key = match std::env::var("STRIKE_API_KEY") {
            Ok(k) if !k.trim().is_empty() => k,
            _ => {
                eprintln!("STRIKE_API_KEY not set — skipping live settlement test");
                return;
            }
        };

        // Use Strike sandbox URL.
        let client = ManagedLightningClient::with_config(
            LightningProvider::Custom,
            "https://api.dev.strike.me".to_string(),
            &key,
        );
        let manager = SettlementManager {
            rail: SettlementRail::Lightning,
            evm: None,
            mesh_llm: None,
            managed_lightning: Some(client),
        };

        // Minimal amount: 1 UCR = 1_000 msat.
        // Strike sandbox: use a pre-generated test invoice from Strike sandbox dashboard.
        let test_invoice = std::env::var("STRIKE_TEST_INVOICE")
            .unwrap_or_else(|_| "lnbc10n1test".to_string());

        let result = manager.settle(1, &test_invoice, "live-test-work-ref");
        assert!(
            result.tx_hash.is_some(),
            "live settlement must return tx_hash: {result:?}"
        );
        assert_eq!(result.rail, SettlementRail::Lightning);
        println!("live settlement tx_hash: {:?}", result.tx_hash);
    }
}
```

### `docs/SETTLEMENT_LIVE_TEST.md` (new)

Document how to run the live test:
```
# Running the live settlement test

1. Create a Strike sandbox account at https://dashboard.strike.me (sandbox environment).
2. Generate an API key.
3. Generate a test invoice for 1 msat from the sandbox dashboard.
4. Run:
   STRIKE_API_KEY=sk_test_... \
   STRIKE_TEST_INVOICE=lnbc... \
   cargo test -p urace-settlement --features live_settlement_test -- live_lightning_settle_real_api
```

## Acceptance criteria

```sh
# Without key: test skips silently, workspace green.
cargo test -p urace-settlement --features live_settlement_test -- live_lightning_settle
# → "STRIKE_API_KEY not set — skipping live settlement test" printed; test passes.

# With key (manual, not CI):
STRIKE_API_KEY=sk_test_... STRIKE_TEST_INVOICE=lnbc... \
cargo test -p urace-settlement --features live_settlement_test -- live_lightning_settle_real_api
# → tx_hash non-null printed.

cargo test --workspace
# → green (feature not compiled unless explicitly requested).
```

## What this closes

Closes the "money has never actually moved" gap. When run with real credentials, this test constitutes the settlement proof. CI remains gated on the mock test; the live test is the human-runnable proof for the financial trust claim.

## Dependencies

Sprint 54 (settlement default path), Sprint 42 (cross-peer UCR settlement framework)
