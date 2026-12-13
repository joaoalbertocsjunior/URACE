# Sprint 204 — Cycle 21 CI gate

**Date:** 2026-12-13  **Closes:** G154

Added to `.github/workflows/release-gate.yml`:
- `intent-llm-proof` (advisory, ANTHROPIC_API_KEY-gated)
- `intent-clarification-proof` (always-runs)
- `propose-dry-run-proof` (always-runs)
- `cycle-21-gate` (hard gate: cycle-20-gate + clarification + dry-run proofs)
