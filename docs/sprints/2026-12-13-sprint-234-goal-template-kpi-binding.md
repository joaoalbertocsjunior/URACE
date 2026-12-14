# Sprint 234 — Bind GoalTemplate.target_metric to live KPI values

**Date:** 2026-12-13  **Closes:** G180  **Status:** Done

`GoalTemplate` gains `target_metric_value: Option<f64>`, `target_metric_direction: Option<String>`, `target_metric_threshold: Option<f64>`; `Goal` gains `kpi_baseline`, `kpi_current`, `kpi_target` fields; `goal_store.update_kpi_progress(goal_id, current_value)` auto-transitions goal to Completed when kpi_current meets kpi_target; `work_dispatch.rs` reads KpiDashboard after each cycle and calls `update_kpi_progress`; test `goal_kpi_binding` asserts goal auto-completes when KPI reaches threshold.
