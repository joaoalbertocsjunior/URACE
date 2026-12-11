# Sprint 167 — Reconstruction prevention gate

**Date:** 2026-12-11
**Status:** 🔲 Planned

## Goal

Enforce M-of-N threshold at reconstruction time. A node holding fewer than threshold shards cannot reconstruct even with a valid key. This closes the partial-possession attack.

## Background

- `urace-exchange/src/fragment.rs` — `reconstruct_atom_gated()` from Sprint 166
- Threshold is encoded in each `FeatureFragment.threshold` field
- `reconstruct_atom()` already checks `frags.len() >= threshold` — this sprint makes the error surfaces and test coverage explicit and adversarial

## Changes required

### `core/crates/urace-exchange/src/fragment.rs`

Strengthen `reconstruct_atom_gated()` to enforce all three invariants:

```rust
// 1. all frags share same atom_id
// 2. all frags share same total_shards
// 3. frags.len() >= frags[0].threshold
```

Expand `FragmentError`:

```rust
pub enum FragmentError {
    InsufficientShards,
    MismatchedAtom,
    InvalidShard,
    ThresholdNotMet { have: u8, need: u8 },
    ShardAtomMismatch,
    InvalidKey,  // added in Sprint 173 adversarial tests; stub variant here
}
```

### `core/crates/urace-exchange/src/fragment_store.rs`

`retrieve_shards_for_atom()` returns partial results without error — caller decides if threshold is met. Add doc comment explaining this design decision.

### New tests

```rust
#[test]
fn threshold_not_met_returns_error()  // reconstruct with threshold-1 shards

#[test]
fn mixed_atom_ids_returns_mismatch()  // frags from two different atoms
```

## Acceptance criteria

```sh
cargo test -p urace-exchange -- reconstruction_prevention
cargo test --workspace
```

Three tests: threshold met → ok; threshold-1 → `ThresholdNotMet`; mixed atoms → `ShardAtomMismatch`.

## What this closes

G117 (partial-possession attack unaddressed). An attacker who can acquire any shard (through DHT observation or cache theft) but holds fewer than the threshold should be structurally blocked from reconstruction. Without this gate, the threshold field is advisory — the enforcement is in the caller, not the library.

## Dependencies

Sprint 166
