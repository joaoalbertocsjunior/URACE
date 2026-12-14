# Sprint 272 — OpenBao secrets adapter + Cycle 39 CI gate

**Date:** 2026-12-13  **Closes:** G221  **Status:** Done

`urace-adapters/src/openbao.rs` — `OpenBaoSecretsAdapter::get_secret(path)` calls OpenBao KV API; used by `EvmSettlementAdapter`, `ManagedLightningClient`, `MeshLlmAdapter` to load API keys instead of `std::env::var` when configured; `secrets.backend: SecretsBackend { EnvVars | OpenBao { endpoint, token_env } }` added to `RuntimeConfig`; `configure secrets-backend openbao` subcommand; `adapters-tier3-compile-proof` always-runs CI job and `cycle-39-gate` hard gate added.
