# Sprint 263 — Goal timestamp type consistency + Cycle 36 CI gate

**Date:** 2026-12-13  **Closes:** G209  **Status:** Done

`Goal.created_at: String` renamed to `created_at_secs: u64` and `completed_at: Option<String>` to `completed_at_secs: Option<u64>` in `goal.rs`; `#[serde(alias = "created_at")]` added for backward-compatible JSONL deserialization of existing state files; all callers updated; `coherence-proof` always-runs CI job and `cycle-36-gate` hard gate added to release-gate.yml.
