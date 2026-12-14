# Sprint 256 — Wire `urace trial` as governance kernel DoD harness

**Date:** 2026-12-13  **Closes:** G202  **Status:** Done

`handle_trial(root, json)` replaces stub in `cli_runtime.rs:40–50`; runs 7 in-process plan.md DoD sub-tests sequentially: minimal kernel boot, authority boundary enforcement, self-certification prevention, crash recovery, cross-executor reconciliation, budget enforcement, executor replaceability; prints pass/fail table per criterion; exits non-zero if any fail; test `trial_command` verifies all 7 sub-tests pass on clean tempdir.
