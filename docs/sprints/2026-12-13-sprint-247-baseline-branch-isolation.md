# Sprint 247 — Baseline branch isolation for OpenHands executor

**Date:** 2026-12-13  **Closes:** G193  **Status:** Done

`openhands_adapter.rs` creates temp branch `urace/work/{request_id}` from `baseline_commit_hash` before `submit()`; OpenHands operates on this branch; `collect()` diffs branch against baseline and passes to `ScopeEnforcer`; on clean diff executor result returned without merging; `work_dispatch.rs` merges branch only after `accept_candidate()` succeeds; on rejection branch deleted; test `baseline_branch_isolation` verifies temp branch created, merge only after acceptance, deletion on rejection.
