# Sprint 37 — OSS Swap Tier 4: proptest + async-trait removal

**Date:** 2026-12-05  
**Branch:** main

## Goals

1. **`proptest`** — replace hand-crafted unit tests for core invariants (cartel detection,
   quorum collector, replay guard, IntentCorpus) with property-based tests. Battle-proven
   methodology; shrinking finds minimal counter-examples rather than just the first failure.

2. **`async-trait` removal** — Rust 1.75 stabilised native async fns in traits. Remove the
   external `async-trait` macro from `urace-web/src/auth.rs` (2 usages). Zero semantic
   change; eliminates an external crate dependency.

## Scope and invariants not touched

- §62z authority boundary — no changes to authority paths.
- Append-only journal — no changes.
- All existing unit tests are retained; property tests are additive.

## Changes

### `core/Cargo.toml`

Added to `[workspace.dependencies]`:
```
proptest = "1"
```

### `core/crates/urace-p2p/Cargo.toml`

Added to `[dev-dependencies]`:
```
proptest = "1"
```

### `core/crates/urace/Cargo.toml`

Added to `[dev-dependencies]`:
```
proptest = "1"
```

### `core/crates/urace-p2p/src/cartel_guard.rs`

Added proptest module for cartel detection: union-find component merging invariants.

### `core/crates/urace/src/intent.rs`

Added proptest module for IntentCorpus: forbidden keywords always rejected regardless of
capitalisation permutations.

### `core/crates/urace-web/src/auth.rs`

Removed `#[async_trait::async_trait]` macro from `AuthLayer` trait impl. Used native
`async fn` in trait instead (Rust 1.75+).

### `core/crates/urace-web/Cargo.toml`

Removed `async-trait` dependency.
