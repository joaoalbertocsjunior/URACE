# Sprint 287 — Cycle 41 CI gate

**Date:** 2026-12-13  **Closes:** G176

`.github/workflows/release-gate.yml` — `executor-taxonomy` job: `cargo test -p urace-executor -- executor_class trust_level injection_fix per_class_validation input_schema`; `urace-config-crate-proof` advisory job (from Sprint 312): `cargo test -p urace-config -- urace_config_deserializes_with_all_defaults && cargo build -p urace-executor -p urace-goals -p urace-work` — marked advisory here because `urace-config` crate is created in Sprint 312 (Cycle 46 by number, but executed immediately after Sprint 287). `cycle-41-gate` hard gate depending on unit, tier1, executor-taxonomy.

**Execution note:** Sprint 312 (`urace-config` shared crate) must be merged immediately after this sprint and before Cycle 43 begins. It unblocks Sprints 298 (Cycle 43), 300, 305 (Cycle 44), 307, 308 (Cycle 45). The `urace-config-crate-proof` CI job will confirm it is merged. CLAUDE.md updated: G172–G176 documented closed; Cycle 41 release gate row added.
