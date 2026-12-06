# Sprint 104 — Crate public API cleanup: semver-safe exports

**Date:** 2026-12-06
**Status:** Planned

## Goal

All public crate APIs (`pub` items in `lib.rs` re-exports) are intentional. Internal implementation types are behind `pub(crate)`. Breaking change candidates are behind a `semver-exempt` comment. `cargo doc --no-deps` builds without warnings.

## Background

Each crate's `lib.rs` has a large re-export surface. For example, `urace-executor/src/lib.rs` exports everything from all submodules. Some items like `AlwaysAllow` (line 120) and `LedgerGrantValidator` are test-only but publicly exported.

`cargo doc` warnings accumulate from missing `///` doc comments on public items. OSS release requires all public items to be documented.

## Gap

1. Test-only types (`AlwaysAllow`, `NativeBootstrapExecutor`) are publicly exported from production crates.
2. Many public functions lack `///` doc comments.
3. `pub use` re-exports from `lib.rs` expose internal types that should be `pub(crate)`.
4. No `#[doc(hidden)]` on internal items used only for integration tests.

## Changes required

### `core/crates/urace-executor/src/lib.rs`

Move `AlwaysAllow` and `LedgerGrantValidator` behind `#[cfg(any(test, feature = "test-utils"))]`.

Add `#[doc(hidden)]` to `NativeBootstrapExecutor` (it is a test/bootstrap utility, not an OSS-facing API).

### All `lib.rs` files

Run `cargo doc --no-deps 2>&1 | grep "warning\[missing_docs\]"` and add `///` doc comments to all flagged items.

The highest-priority crates (most public surface area):
- `urace-authority/src/lib.rs`
- `urace-qualification/src/lib.rs`
- `urace-work/src/lib.rs`
- `urace-settlement/src/lib.rs`

### `core/crates/urace-executor/src/lib.rs`

Add module-level doc comment:
```rust
//! Executor crate: sandboxed task execution, adapter contracts, and cost/quality scoring.
```

Ensure all `pub use` items reference types that have at least a one-line doc comment in their source file.

### `core/Cargo.toml` or workspace

Add `[profile.doc]` or clippy lint:
```toml
[workspace.lints.rustdoc]
missing_docs = "warn"
```

## Acceptance criteria

```sh
cargo doc --no-deps 2>&1 | grep -c "warning\[missing_docs\]"
# → 0 (no missing doc warnings)

cargo doc --no-deps
# → builds successfully with no errors

cargo test  # workspace green
```

## Dependencies

Sprint 71 (Tier 1 done), Sprint 90 (Tier 2 done) — API surface stabilised before cleanup
