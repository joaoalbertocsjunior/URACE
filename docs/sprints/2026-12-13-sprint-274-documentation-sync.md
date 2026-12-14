# Sprint 274 — Documentation sync — README and docs/spec/ reflect current architecture

**Date:** 2026-12-13  **Closes:** G223  **Status:** Done

`README.md` rewritten with governance-first composition diagram, accurate capability claims backed by test names, removed "not ready for general use" notices; `docs/spec/runtime.md` synced with current `LoopContext`, `dispatch_work`, governance kernel wiring; `docs/api/CLI_REFERENCE.md` regenerated from actual `--help` output; test `docs_accuracy` asserts each CLI command in --help has a non-stub handler.
