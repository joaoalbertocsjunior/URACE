# Sprint 251 — Policy engine switcher CLI + Cycle 33 CI gate

**Date:** 2026-12-13  **Closes:** G197  **Status:** Done

`configure policy-engine <native|cedar|opa>` subcommand added to cli.rs; `handle_configure_policy_engine(root, engine)` writes `policy_engine` to config.toml; test `policy_engine_switcher` switches to Cedar, runs §62z bypass test verifying denial, switches back to native, verifies same; `cedar-policy-proof` always-runs CI job and `cycle-33-gate` hard gate added to release-gate.yml.
