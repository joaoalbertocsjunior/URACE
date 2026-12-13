# Sprint 215 — AppendStore<T> trait: unify storage backends

**Date:** 2026-12-13
**Cycle:** 25 — DRY/KISS Refactor
**Status:** ✅ Done

## Goal

Eliminate the JSONL open+serialize+writeln pattern that was copy-pasted into `FeatureIndex`, `TemplateStore`, and other storage backends. Provide a reusable `AppendStore<T>` trait and `JsonlStore<T>` concrete type so future stores don't repeat the same ~20 lines.

## What was built

- `urace-state/src/append_store.rs` — `AppendStore<T>` trait + `JsonlStore<T>` with 4 unit tests
- `FeatureIndex` refactored to delegate to `JsonlStore<FeatureIndexEntry>` (removes duplicate open/write/list boilerplate)
- `AppendStore` and `JsonlStore` re-exported from `urace-state::lib`

## Tests

```sh
cargo test -p urace-state -- append_store
```

4 tests: append+list, trait-object dispatch, empty-on-missing, nested-dir creation.
