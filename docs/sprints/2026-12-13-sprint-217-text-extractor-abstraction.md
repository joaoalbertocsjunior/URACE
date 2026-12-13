# Sprint 217 — TextExtractor abstraction: IntentParser + OutcomeMiner

**Date:** 2026-12-13
**Cycle:** 25 — DRY/KISS Refactor
**Status:** ✅ Done

## Goal

Eliminate the duplicate `scope_for()` function and scope keyword table that existed in both `IntentParser` and `OutcomeMiner`. Both independently maintained the same ~9 scope keyword sets and the same title-truncation logic.

## What was built

- `urace-goals/src/text_extractor.rs` — shared `scope_for()`, `truncate_title()`, `KNOWN_SCOPES`
- `IntentParser`: removed local `KNOWN_SCOPES` const and `scope_for` fn; uses `text_extractor`
- `OutcomeMiner`: removed `OnceLock`-based duplicate scope table and `scope_for` fn; uses `text_extractor`

## Tests

```sh
cargo test -p urace-goals -- text_extractor intent_parser::tests outcome_miner::tests
```

20 tests pass.
