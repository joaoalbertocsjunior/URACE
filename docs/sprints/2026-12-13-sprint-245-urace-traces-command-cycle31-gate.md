# Sprint 245 — `urace traces` command + Cycle 31 CI gate

**Date:** 2026-12-13  **Closes:** G191  **Status:** Done

OTel file exporter writes to `state/traces.jsonl` when OTLP endpoint absent; `Traces { tail: usize, json: bool }` command added to cli.rs; `handle_traces(root, tail, json)` reads last N entries from `state/traces.jsonl` and prints table (span_name | duration_ms | lifecycle_id | outcome) or JSON; `otel-proof` always-runs CI job and `cycle-31-gate` hard gate added to release-gate.yml.
