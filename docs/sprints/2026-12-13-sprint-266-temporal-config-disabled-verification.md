# Sprint 266 — Temporal config wiring + feature-flag verification

**Date:** 2026-12-13  **Closes:** G215  **Status:** Done

`configure temporal-endpoint <url>` subcommand writes `runtime_workflow.temporal_endpoint` to config.toml; test `temporal_disabled_verification` builds without `--features temporal` and runs full governance kernel proof (Sprint 226 suite), proving Temporal is fully optional and zero governance tests are affected by its absence.
