# Sprint 190 — Lightning persistent node testnet integration

**Date:** 2026-12-12
**Status:** 🔲 Planned

## Goal

Wire `SettlementManager` to the real Strike sandbox API (`STRIKE_API_KEY` env) with actual invoice generation and payment confirmation. `LightningSettlementAdapter::connect_testnet()` validates credentials on startup; `SettlementManager::health_check()` returns rail status including `connected/error/unconfigured`. The `LightningRail` persistent adapter field (closed in G92) has never been validated against real Strike sandbox credentials — this sprint closes that validation gap. All testnet code is env-gated and `#[ignore]`-guarded without the env variable.

## Background

- `urace-settlement/src/lightning.rs` — `LightningSettlementAdapter` with persistent `adapter: Option<Arc<LightningSettlementAdapter>>` field (Sprint 133/G92); testnet path exists but credentials not validated
- `urace-settlement/src/settlement_manager.rs` — `SettlementManager`; no `health_check()` method
- `urace-settlement/tests/` — `lightning_roundtrip.rs` exists (Sprint 135); testnet-specific test absent
- Strike sandbox API: `https://api.strike.me/v1/` with `STRIKE_API_KEY` bearer token

## Changes required

### `urace-settlement/src/lightning.rs`

Add `connect_testnet(api_key: &str) -> Result<Self>` constructor that:
1. Calls `GET /v1/accounts/handle/balance` with bearer auth to validate the key
2. Returns `Err(LightningError::AuthFailed)` if status is 401 or 403
3. Stores the validated key for subsequent calls

### `urace-settlement/src/settlement_manager.rs`

Add `health_check() -> SettlementHealth` method. `SettlementHealth` is an enum: `Connected { rail: String }`, `Error { rail: String, reason: String }`, `Unconfigured`. For the lightning rail, delegates to `LightningSettlementAdapter::ping()` (a lightweight `GET /v1/accounts/handle/balance` call). For EVM, checks RPC reachability. For `none` rail, returns `Unconfigured`.

### `urace-settlement/tests/lightning_testnet.rs`

New test file. Test `lightning_testnet_connect_env_gated` marked `#[ignore]`:
```rust
#[ignore = "requires STRIKE_API_KEY env var"]
#[tokio::test]
async fn lightning_testnet_connect_env_gated() {
    let api_key = std::env::var("STRIKE_API_KEY").expect("STRIKE_API_KEY required");
    let adapter = LightningSettlementAdapter::connect_testnet(&api_key).await
        .expect("should connect to Strike sandbox");
    let health = adapter.ping().await;
    assert!(health.is_ok(), "ping failed: {:?}", health);
}
```

## Acceptance criteria

```sh
# With STRIKE_API_KEY set:
cargo test -p urace-settlement --test lightning_testnet -- lightning_testnet_connect_env_gated
# Without STRIKE_API_KEY: test is #[ignore]'d and suite passes
cargo test -p urace-settlement --test lightning_testnet
```

## What this closes

G140 — Lightning testnet credentials have never been validated end-to-end; the persistent adapter field exists structurally but `connect_testnet()` and `health_check()` are absent, so operators cannot verify their Strike API key works before first settlement.

## Dependencies

None
