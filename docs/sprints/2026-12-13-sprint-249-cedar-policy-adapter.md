# Sprint 249 — Cedar policy adapter

**Date:** 2026-12-13  **Closes:** G195  **Status:** Done

`urace-authority/src/cedar_adapter.rs` — `CedarPolicyAdapter` implementing `PolicyStore` trait; Cedar schema maps Principal=OperatorId|ExecutorId, Action=scope_operations, Resource=work_id|goal_id|ledger_id; `cedar-policy = { version = "3", optional = true }` added to workspace Cargo.toml under `cedar` feature; all existing §62z tests pass against `CedarPolicyAdapter`.
