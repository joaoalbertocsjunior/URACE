# Sprint 242 — OpenTelemetry spans on lifecycle core path

**Date:** 2026-12-13  **Closes:** G188  **Status:** Done

OTel spans wired in `work_dispatch.rs` and `runtime_loop/mod.rs` using crates already declared in Cargo.toml: root span `urace.dispatch_work` with child spans `urace.quality_gate`, `urace.evidence_admissibility`, `urace.reconciliation`, `urace.acceptance`, `urace.mint`; `urace.cycle` span in run_cycle tagged with cycle_count and goal_id; OTel pipeline initialized in `handle_run()` with OTLP exporter when `OTEL_EXPORTER_OTLP_ENDPOINT` set, stdout exporter otherwise; test `otel_spans` uses in-memory exporter to assert all spans recorded.
