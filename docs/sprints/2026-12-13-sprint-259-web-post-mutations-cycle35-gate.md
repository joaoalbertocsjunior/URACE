# Sprint 259 — Wire web POST mutations via RuntimeHandle + Cycle 35 CI gate

**Date:** 2026-12-13  **Closes:** G205  **Status:** Done

Web POST endpoints fully wired via `AppState::runtime_handle`: `POST /api/goals/add` calls `runtime_handle.add_goal()`, `POST /api/inbox/apply` calls `apply_inbox_item()`, `POST /api/fleet/run` calls `run_executor_task()`, `POST /api/products/switch` calls `switch_product_source()`; corresponding `RuntimeHandle` methods added to `loop_context.rs`; `web-mutations-proof` always-runs CI job and `cycle-35-gate` hard gate added.
