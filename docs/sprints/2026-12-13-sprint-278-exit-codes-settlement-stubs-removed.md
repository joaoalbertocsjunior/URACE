# Sprint 278 — Fix partial-result exit codes and remove settlement stubs

**Date:** 2026-12-13  **Closes:** G210  **Status:** Done

`handle_classify()` and `handle_derive()` in `cli_metrics.rs` now exit with code `2` (partial success) when executor unavailable and only heuristic result returned, with `[partial — executor required for full result]` on stderr; `TopologyLock` struct (lib.rs ~91) and `ArchitectureCertificate` struct (lib.rs ~107) removed from `urace-settlement/src/lib.rs` — no implementation path existed; test `exit_codes_and_stubs` verifies exit code 2 and confirms stubs absent.
