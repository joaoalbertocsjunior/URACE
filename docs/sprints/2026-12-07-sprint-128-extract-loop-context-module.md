# Sprint 128 — Extract LoopContext into `loop_context.rs`

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Refactor `runtime_loop/mod.rs` by extracting the `LoopContext` struct definition and its 476-line `impl LoopContext { pub fn new(...) }` block into a dedicated `loop_context.rs` module, reducing `mod.rs` from 3,588 lines to ~3,000 lines.

## Background

`runtime_loop/mod.rs` is 3,588 lines. `LoopContext` struct definition spans lines 154–253 (100 lines, 50+ fields). `LoopContext::new()` spans lines 255–731 (476 lines of initialization logic). The bulk after that (lines 1146–3588) is the `#[cfg(test)]` block. Any change to `LoopContext::new()` requires scrolling past the entire runtime loop and all tests to find the §62z and HMAC invariant initialization paths.

## Changes required

### `runtime_loop/loop_context.rs` (new file)

Move lines 154–731 from `mod.rs` into this file:
- `pub struct LoopContext { ... }` with all 50+ fields
- `impl LoopContext { pub fn new(...) -> Result<Self> { ... } }`
- Helpers used only by `new()`: `sanitise_goal_id()`, `derive_peer_id()`, `compute_midnight_utc()`, `archive_daily_spend()`, `derive_journal_key()` — export as `pub(crate)`

### `runtime_loop/mod.rs`

Replace moved lines with:
```rust
mod loop_context;
pub use loop_context::{LoopContext, sanitise_goal_id, derive_peer_id, compute_midnight_utc, archive_daily_spend, derive_journal_key};
```

Update any `use super::` references in `work_dispatch.rs`, `cycle.rs`, and `p2p_routing.rs` that relied on `LoopContext` being defined inline.

## Acceptance criteria

```sh
wc -l core/crates/urace/src/runtime_loop/mod.rs           # expect ≤ 3000
wc -l core/crates/urace/src/runtime_loop/loop_context.rs  # expect ≥ 500
cargo test --workspace
cargo clippy --workspace
```

## Why this is not a rabbit hole

`runtime_loop/mod.rs` is 3,588 lines. `LoopContext::new()` is 476 lines starting at line 256. Any change to it has an outsized regression risk for §62z and HMAC invariants. Extracting it to `loop_context.rs` does not change any behavior — it makes the invariant-critical code independently navigable and reduces the blast radius of future edits to that block.

## Dependencies

Requires submodule imports to be adjustable (they currently use `use super::` and `use crate::` patterns). No breaking changes to public API (`LoopContext` remains publicly exported from `runtime_loop`).
