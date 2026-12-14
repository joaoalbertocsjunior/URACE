# Sprint 246 — URACE-layer diff enforcement on OpenHands results

**Date:** 2026-12-13  **Closes:** G192  **Status:** Done

`urace-executor/src/scope_enforcer.rs` — `ScopeEnforcer::verify_diff(diff, allowed_paths, forbidden_paths)` using path prefix matching returns `ScopeClean | ScopeViolation`; `openhands_adapter.rs` calls `ScopeEnforcer::verify_diff()` after `collect()` using changed file paths from result artifacts; on `ScopeViolation`, returns `GovernanceViolation` failure mode; enforcement is at URACE layer regardless of OpenHands behavior; test `scope_enforcement` asserts diff touching forbidden_paths triggers GovernanceViolation.
