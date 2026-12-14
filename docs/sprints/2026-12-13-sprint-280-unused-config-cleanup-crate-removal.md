# Sprint 280 — Activate unused config fields and remove empty crate

**Date:** 2026-12-13  **Closes:** G212  **Status:** Done

`logging.m2m_diagnostic` now writes full executor request/response to `state/m2m_diag.jsonl` when true (implemented in `work_dispatch.rs`); `network.relay_only` now used in `p2p_service.rs` to skip direct peer connections and route via relay nodes when true; `urace-economics` crate removed from workspace after Sprint 261 empties it — `Cargo.toml` updated, all imports removed; test `config_fields_active` verifies both fields produce observable behavior.
