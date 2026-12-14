# Sprint 235 — ROI ledger per accepted contribution

**Date:** 2026-12-13  **Closes:** G181  **Status:** Done

`urace-ledger/src/roi_ledger.rs` — `RoiLedger` with append-only JSONL at `state/roi_ledger.jsonl`; each entry: `contribution_id`, `goal_id`, `execution_cost_usd`, `quality_delta`, `kpi_improvement: HashMap<String,f64>`, `timestamp_secs`; `total_roi()` computes sum(quality_delta × value_weight) / total_cost_usd; `work_dispatch.rs` calls `roi_ledger.record_contribution()` after `accept_candidate()`; `handle_metrics_roi()` in `cli_metrics.rs` prints ROI table; test `roi_ledger` verifies JSONL append-only and computation.
