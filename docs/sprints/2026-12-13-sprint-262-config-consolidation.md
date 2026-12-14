# Sprint 262 — RuntimeConfig consolidation — merge openhands_config.json

**Date:** 2026-12-13  **Closes:** G208  **Status:** Done

`handle_executor_configure()` in `cli_integration.rs` now writes `executor.openhands_base_url` to `config.toml` via `configure_field()` instead of `state/openhands_config.json`; `LoopContext::new()` reads `openhands_base_url` only from `RuntimeConfig.executor`; `openhands_config.json` read path removed; test `config_consolidation` verifies single config store and no `openhands_config.json` created.
