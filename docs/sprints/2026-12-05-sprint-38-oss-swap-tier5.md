# Sprint 38 — OSS Swap Tier 5: strum Display on AuditKind and RunPhase

**Date:** 2026-12-05  
**Branch:** main

## Goals

Replace remaining manual Display impls that use the serde_json round-trip hack or
explicit match arms with `strum_macros::Display`, continuing the pattern from Sprint 36.

1. **`AuditKind`** (`urace-audit-types`) — Display impl called `serde_json::to_string(self)`
   then stripped quotes. Allocates on every format call, fails silently on serde error.
   strum `serialize_all = "snake_case"` + `#[strum(to_string = "{0}")]` on `Custom(String)`
   gives a zero-allocation, compile-time-validated Display.

2. **`RunPhase`** (`urace-product`) — 5-arm manual Display match outputting SCREAMING_SNAKE_CASE
   strings duplicating the `serde(rename_all = "SCREAMING_SNAKE_CASE")` attribute.
   strum `serialize_all = "SCREAMING_SNAKE_CASE"` replaces the impl.

## Invariants not touched

- §62z authority boundary — no changes to authority paths.
- Append-only journal — no changes.
- serde serialization of both enums is unchanged (driven by `#[serde(rename_all = ...)]`
  which is independent of strum).

## Behavior change

`AuditKind::Custom("foo")` previously displayed as `{"custom":"foo"}` (JSON object),
now displays as `foo` (the inner value directly). The old behavior was a bug in the
serde_json round-trip approach — the `trim_matches('"')` only strips outer double-quotes
from string-typed JSON values, not from JSON objects. `Custom` was always rendering as
the JSON object representation.

## Changes

### `core/crates/urace-audit-types/Cargo.toml`

Added `strum_macros.workspace = true` to `[dependencies]`.

### `core/crates/urace-audit-types/src/kinds.rs`

- Added `#[derive(strum_macros::Display)]` + `#[strum(serialize_all = "snake_case")]`
- Added `#[strum(to_string = "{0}")]` on `Custom(String)`
- Removed `impl std::fmt::Display for AuditKind`

### `core/crates/urace-product/Cargo.toml`

Added `strum_macros.workspace = true` to `[dependencies]`.

### `core/crates/urace-product/src/portfolio_runner.rs`

- Added `#[derive(strum_macros::Display)]` + `#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]`
- Removed `impl std::fmt::Display for RunPhase`
