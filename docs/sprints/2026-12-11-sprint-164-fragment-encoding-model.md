# Sprint 164 — Fragment encoding model

**Date:** 2026-12-11
**Status:** ✅ Done

## Goal

Add `FeatureFragment` struct + `fragment_atom()` / `reconstruct_atom()` to `urace-exchange`. A node holding an atom can currently use it without paying — fragmentation is the enforcement mechanism that makes borrow-or-fail mandatory.

## Background

- `urace-exchange/src/feature_catalog.rs:126-159` — `FeatureAtom` struct; atoms currently indivisible
- `urace-exchange/src/feature_equity.rs:108-150` — `acquire()` / `release()` whole-atom borrowing
- No fragment module exists yet

## Changes required

### New file: `core/crates/urace-exchange/src/fragment.rs`

```rust
pub struct FeatureFragment {
    pub atom_id: String,
    pub shard_index: u8,
    pub total_shards: u8,
    pub threshold: u8,
    pub shard_data: Vec<u8>,
    pub fragment_id: String,  // sha384(atom_id + shard_index as hex)
}

pub enum FragmentError {
    InsufficientShards,
    MismatchedAtom,
    InvalidShard,
}

pub fn fragment_atom(
    atom_id: &str,
    data: &[u8],
    total: u8,
    threshold: u8,
) -> Vec<FeatureFragment>

pub fn reconstruct_atom(frags: &[FeatureFragment]) -> Result<Vec<u8>, FragmentError>
```

XOR-based N-of-M split: generate random pads for shards 1..N-1; last shard = XOR of all. No external crypto dep.

### `core/crates/urace-exchange/src/lib.rs`

Export `fragment` module and re-export `FeatureFragment`, `FragmentError`, `fragment_atom`, `reconstruct_atom`.

## Acceptance criteria

```sh
cargo test -p urace-exchange -- fragment
cargo test --workspace
```

Round-trip test: fragment 32-byte payload into 3-of-5 shards, reconstruct from any 3.

## What this closes

G114 (atoms indivisible; free-rider problem unaddressed). Without this, any node that caches an atom locally has no enforcement barrier to use it indefinitely without borrowing. Fragmentation makes possession without equity acquisition structurally impossible to exploit — you need threshold shards and you cannot get them without the equity flow (Sprint 166).

## Dependencies

None
