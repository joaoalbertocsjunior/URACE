# Sprint 226 — Governance kernel adversarial E2E proof + Cycle 26 CI gate

**Date:** 2026-12-13  **Closes:** G172  **Status:** Done

`tests/governance_kernel_proof.rs` — 5 adversarial tests: fabricated_evidence_rejected, stale_baseline_reconciliation_rejects, self_certification_blocked, concurrent_executor_reconciliation (one valid one stale, only valid accepted), governance_path_full_cycle (plan→reconcile→evidence→accept→mint chain); `governance-kernel-proof` always-runs CI job and `cycle-26-gate` hard gate added to release-gate.yml.
