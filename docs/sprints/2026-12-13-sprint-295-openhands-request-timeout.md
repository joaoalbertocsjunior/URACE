# Sprint 295 — OpenHands adapter request + task timeouts

**Date:** 2026-12-13  **Closes:** G185  **Status:** Done

Connection timeout vs task timeout are distinct: initial connect and response retrieval must be fast; polling for a long-running AIAgent task may legitimately take 30+ minutes.

`urace-executor` crate — `ExecutorConfig` (defined here, not in `urace`, to avoid crate boundary issue — `urace/src/config.rs` re-exports it) gains two fields: `connection_timeout_secs: u64` (default 30) applied to `start_conversation()` and `get_result()`; `task_timeout_secs: u64` (default 1800 = 30 min) applied as a total deadline for the `poll_conversation()` loop — if the loop runs longer than `task_timeout_secs`, it returns `ExecutorAdapterError::TaskTimeout`.

`openhands_adapter.rs` — two reqwest clients: `connect_client` (timeout=`connection_timeout_secs`), `poll_client` (no per-request timeout, controlled by loop deadline). Loop tracks `start_instant` and checks `start_instant.elapsed() >= task_timeout_secs` on each poll iteration.

`ExecutorAdapterError::TaskTimeout` variant added — circuit breaker treats it as `UnavailabilityClass::ExecutionEnvironment` (not `NetworkError`), triggering appropriate backoff.

Tests: `connection_timeout_fires_on_hung_start`; `task_timeout_fires_on_long_poll`; `poll_timeout_does_not_fire_within_limit`.
