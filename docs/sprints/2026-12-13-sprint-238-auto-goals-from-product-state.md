# Sprint 238 — Auto-goal engine reads product state metrics

**Date:** 2026-12-13  **Closes:** G184  **Status:** Done

`AutoGoalEngine::suggest_goals()` signature extended with `product_state: &ProductStateMetrics` and `kpi_dashboard: &KpiDashboard`; goal-generation rules: `lint_warnings > 0` → "fix lint warnings", `todo_count > 10` → "resolve TODO comments", `dep_audit_advisories > 0` → "update vulnerable dependencies", KPI below threshold → KPI goal using matching GoalTemplate; deterministic `goal_id = hash(scope + title)` prevents duplicate proposals; test `auto_goals_from_product` verifies goals generated from ProductStateMetrics without user input.
