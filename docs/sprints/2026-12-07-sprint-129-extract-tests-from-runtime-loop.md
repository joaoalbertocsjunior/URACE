# Sprint 129 — Extract test module from `mod.rs`

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Move the 2,443-line `#[cfg(test)] mod tests { ... }` block from `runtime_loop/mod.rs` into integration-style test files in `urace/tests/`, reducing `mod.rs` from ~3,000 lines (after Sprint 128) to ~1,200 lines.

## Background

Lines 1146–3588 of `mod.rs` are a monolithic test module (68% of the file). Most tests use public APIs and can be converted to integration tests. A small residual block of ~100–200 lines must remain for tests that require `use super::*` access to private fields or functions.

## Changes required

### `urace/tests/runtime_loop_tests.rs` (new file)

Extract all public-API tests: tests for `LoopContext::new()`, `run_loop()`, `load_status()`, `save_status()`. Replace `use super::*` with explicit imports from `urace::runtime_loop::{LoopStatus, load_status, save_status}`. Use `tempfile::TempDir` for temporary directories. Register async tests with `#[tokio::test]`.

### `runtime_loop/mod.rs`

Retain a minimal `#[cfg(test)] mod tests { ... }` block (~100–200 lines) only for tests that directly access private struct fields or private functions (e.g., `sanitise_goal_id` edge cases if `pub(crate)` visibility is insufficient).

Add `tempfile` to `dev-dependencies` in `urace/Cargo.toml` if not already present.

## Acceptance criteria

```sh
wc -l core/crates/urace/src/runtime_loop/mod.rs  # expect ≤ 1200
cargo test --workspace 2>&1 | grep -E "test result:"  # same count before and after
cargo test -p urace --test runtime_loop_tests
cargo clippy --workspace
grep -c "#\[test\]" core/crates/urace/src/runtime_loop/mod.rs  # expect 0 or very small
```

## Why this is not a rabbit hole

68% of `runtime_loop/mod.rs` (2,443 lines) is `#[cfg(test)] mod tests`. Extracting these to `tests/runtime_loop_tests.rs` shrinks the production file by two-thirds and makes it possible to audit `run_loop()` without scrolling past 2,000 lines of test scaffolding. No behavior changes; only file boundaries change.

## Dependencies

Requires public re-exports from `runtime_loop` module (from Sprint 128). Requires `tempfile` crate for test temp directories. Tests must be independent of global state.
