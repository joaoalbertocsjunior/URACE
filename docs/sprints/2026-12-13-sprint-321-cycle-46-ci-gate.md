# Sprint 321 — Cycle 46 CI gate

**Date:** 2026-12-13  **Closes:** G220  **Status:** Done

`.github/workflows/release-gate.yml` — jobs added:

`urace-config-crate-proof`: `cargo test -p urace-config -- all_config_fields_have_serde_defaults && cargo build -p urace-executor -p urace-goals -p urace-work` (verifies crate boundary resolution compiles).

`replayability-proof`: `cargo test -p urace-ledger -- replay_range goal_state_changes`.

`audit-export-proof`: `cargo test -p urace -- audit_export_covers_all_event_types audit_export_json_parseable`.

`otel-provenance-proof`: `cargo test -p urace-adapters -- dispatch_span_carries_goal_id settlement_span_carries_authority_grant_id`.

`intoto-chain-proof`: `cargo test -p urace-adapters -- link_record_includes_trigger_chain_materials`.

`feature-registration-proof`: `cargo test -p urace -- langgraph_registered mesh_llm_absent_without_feature`.

`anti-thrashing-proof`: `cargo test -p urace-goals -- no_adjustment_before_min_observations adjustment_fires_when_conditions_met`.

`p2p-market-kpi-proof`: `cargo test -p urace-work -- bid_volume clearing_price_history && cargo test -p urace -- kpi_market`.

`schema-migration-proof`: `cargo test -p urace-ledger -- schema_version_written migrate_adds_missing_fields && cargo test -p urace -- doctor_warns_stale_schema`.

`cycle-46-gate` hard gate depending on unit, tier1, all nine proof jobs above. CLAUDE.md updated: G202–G220 documented closed; Cycle 46 release gate row added.
