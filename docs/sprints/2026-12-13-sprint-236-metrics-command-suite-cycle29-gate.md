# Sprint 236 — `urace metrics` command suite + Cycle 29 CI gate

**Date:** 2026-12-13  **Closes:** G182  **Status:** Done

`MetricsCommands` gains `Kpis` (KPI name/baseline/current/delta/trend table), `Roi` (cost vs quality table), `Velocity` (goals/week, avg delta, avg cost from roi_ledger.jsonl); all three handlers in `cli_metrics.rs`; `kpi-pipeline-proof` always-runs CI job (`cargo test -p urace --test kpi_ingestion kpi_binding roi_ledger`) and `cycle-29-gate` hard gate added to release-gate.yml.
