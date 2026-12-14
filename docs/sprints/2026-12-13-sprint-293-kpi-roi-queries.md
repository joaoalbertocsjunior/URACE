# Sprint 293 — KPI ROI queries from provenance data

**Date:** 2026-12-13  **Closes:** G183

`urace/src/cli_metrics.rs` — `urace kpi roi [--scope <scope>]` groups `CostRecord` entries by `goal_id`, joins with `CreditLedger` mint entries by `goal_id`, computes `UCR minted / USD cost` per goal and prints summary table per scope. `urace kpi savings-by-class` groups `SavingsRecord` by `executor_class` and prints average savings % and sample count per class. `urace kpi goal-completion-rate [--scope <scope>]` reads `GoalStore`, groups by scope, computes `accepted / total` ratio. Tests: `kpi_roi_computable_from_provenance`, `savings_by_class_groups_correctly`, `goal_completion_rate_by_scope`.
