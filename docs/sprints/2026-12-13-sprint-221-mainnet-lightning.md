# Sprint 221 — Mainnet Lightning Settlement Path

**Gap closed:** G167 — no mainnet Lightning path; testnet only  
**Date:** 2026-12-13

## Changes
- `managed_lightning.rs`: `LightningNetwork` enum (`Testnet`/`Mainnet`); `network` field on `ManagedLightningClient`; `connect_mainnet()` validates key against Strike mainnet balance endpoint; `from_env()` and `with_config()` default to `Mainnet`

## Tests
- `mainnet_lightning_health_check_returns_ready` — `SettlementManager` with `managed_lightning = Some(...)` → `health_check()` returns `Connected { rail: "managed_lightning" }`
- `lightning_network_mainnet_is_default_for_from_env` — `from_env` sets `network = Mainnet`
