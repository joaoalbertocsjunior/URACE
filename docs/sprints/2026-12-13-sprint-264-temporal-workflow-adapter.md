# Sprint 264 — Temporal lifecycle workflow adapter (optional)

**Date:** 2026-12-13  **Closes:** G213  **Status:** Done

`urace/src/runtime_loop/temporal_adapter.rs` — `TemporalLifecycleAdapter` wrapping the daemon loop as a Temporal workflow; each lifecycle stage (dispatch, evaluate, accept, settle) is a Temporal activity; `temporal-sdk = { version = "0.1", optional = true }` added to Cargo.toml under `temporal` feature flag; `handle_run()` uses `TemporalLifecycleAdapter` when `config.runtime_workflow.temporal_endpoint` set; `cargo build --features temporal` compiles.
