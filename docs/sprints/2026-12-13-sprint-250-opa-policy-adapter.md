# Sprint 250 — OPA policy adapter

**Date:** 2026-12-13  **Closes:** G196  **Status:** Done

`urace-authority/src/opa_adapter.rs` — `OpaPolicyAdapter` implementing `PolicyStore` calling OPA REST API `/v1/data/urace/authz/allow`; default Rego policy file at `config/policy.rego` maps URACE scopes; `policy_engine: PolicyEngine` enum (`Native | Cedar | Opa { endpoint }`) added to `RuntimeConfig`; `LoopContext::new()` builds `Arc<dyn PolicyStore>` from config; OPA adapter `#[ignore]` test passes against live OPA when `OPA_ENDPOINT` set.
