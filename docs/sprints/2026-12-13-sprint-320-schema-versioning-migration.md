# Sprint 320 — JSONL schema versioning, migration, config defaults guard

**Date:** 2026-12-13  **Closes:** G211, G212  **Status:** Done

**JSONL schema versioning:** `urace-ledger/src/schema_version.rs` — `SchemaVersion { file: String, version: u32, written_at: u64 }` struct; `SchemaVersionStore` reads/writes `state/schema_versions.json`. Each JSONL file that changed schema in Cycles 42–45 is registered: `cost_ledger` → v2 (adds cost_type/goal_id); `goals` → v2 (adds trigger_chain/base_priority); `settlement_records` → v2 (adds goal_id); `reputation` → v2 (adds goal_id); `token_usage` → v1 (new). `urace doctor` warns when any file's on-disk version < current version.

**Migration:** `urace migrate [--dry-run]` command in `urace/src/cli_runtime.rs`. For each file at old version: reads all records, adds missing fields with their serde defaults, rewrites the file atomically (write to `.tmp`, rename). `--dry-run` prints what would change without writing. After migration: `schema_versions.json` updated.

**Config defaults guard:** audit of all new config structs (`ResilienceConfig`, `AutoTuneConfig`, `ExecutorParams`, `NetworkParams`) — every field has `#[serde(default = "fn")]` with a named default function (not inline `default`). CI enforces: `cargo test -p urace-config -- all_config_fields_have_serde_defaults` — test deserializes each struct from an empty JSON object `{}` and asserts no error.

**Live-reload note:** `urace configure` commands that modify `config.yaml` print: "Config updated. Restart URACE for changes to take effect." No silent stale config.

Tests: `schema_version_written_on_first_run`; `doctor_warns_on_stale_schema`; `migrate_adds_missing_fields`; `migrate_dry_run_does_not_write`; `all_config_fields_have_serde_defaults`.
