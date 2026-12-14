# Sprint 314 — Audit log export

**Date:** 2026-12-13  **Closes:** G205  **Status:** Done

`urace/src/cli_runtime.rs` — `urace audit export [--from <epoch>] [--to <epoch>] [--format json|csv|text] [--out <path>]`. Distinct from `urace goals trace` (single-goal debug) — this is a time-bounded compliance report across all goals, all costs, and all settlements.

`urace-ledger/src/audit_exporter.rs` — `AuditExporter::export(from_unix, to_unix, format) -> AuditReport`. `AuditReport` contains: (1) all `Goal` entries created/modified in range with `trigger_chain`, `authority_grant_id`, `created_by`; (2) all `CostRecord` entries in range with `cost_type`, `goal_id`, `executor_class`; (3) all `SettlementRecord` entries in range with `goal_id`, rail, amount; (4) all `JournalEvent` entries in range; (5) summary: total USD, total UCR minted, goals by status, cost by type. JSON format is machine-readable; CSV is spreadsheet-compatible; text is human table.

§62z note: `urace audit export` is a read-only operation — no authority gate required. Sensitive fields (private keys, raw API keys) are never written to any JSONL state file (existing invariant), so export is safe.

`state/*.jsonl` files are gitignored; exported audit files are written to operator-specified `--out` path, never to `state/`.

Tests: `audit_export_covers_all_event_types`; `export_json_is_parseable`; `export_csv_has_correct_columns`; `export_respects_time_range`.
