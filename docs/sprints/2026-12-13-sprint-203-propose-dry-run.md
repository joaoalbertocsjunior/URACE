# Sprint 203 — urace propose --dry-run intent confirmation

**Date:** 2026-12-13  **Closes:** G153

Added `--dry-run` flag to `ProposeArgs`.
`handle_propose` short-circuits before authority gate when `dry_run=true`:
prints title/scope/priority/confidence and any clarification question without
writing to the goal store.
Tests in `urace/tests/propose_dry_run.rs`.
