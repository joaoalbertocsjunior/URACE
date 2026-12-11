# Sprint 172 — CLI exposure

**Date:** 2026-12-11
**Status:** ✅ Done

## Goal

Surface fragment/set operations in the CLI so operators can inspect and use the feature economy. Without CLI, the layer exists but is unusable from the shell.

## Background

- `urace/src/cli_integration.rs` — existing `urace features` subcommands (`--query`, Sprint 150/G103)
- `urace/src/cli.rs` — CLI argument definitions
- `urace/src/main.rs` — 364 lines after refactor (Sprint 131/G90)

## Changes required

### `urace/src/cli.rs`

Add subcommand variants under the `Features` command:

```rust
Compose {
    atom_ids: Vec<String>,
    purpose: String,
},
BorrowSet {
    set_id: String,
},
FragmentStatus {
    atom_id: String,
},
```

### `urace/src/cli_integration.rs`

Add arms:

- `Compose { atom_ids, purpose }` → calls `FeatureCatalog::compose_features()`, prints set ID
- `BorrowSet { set_id }` → calls `SetEquityLedger::borrow_set()`, prints per-owner payment breakdown table
- `FragmentStatus { atom_id }` → calls `FragmentStore::retrieve_shards_for_atom()`, prints shard count / threshold / availability percentage

### `urace/src/cli_runtime.rs` (status output)

`urace status --network`: add "Fragment shards available: N" count per atom in the network section.

## Acceptance criteria

```sh
cargo test -p urace -- cli_features
cargo test --workspace
```

Parse `urace features compose`, `urace features borrow-set`, `urace features fragment-status` without panic.

## What this closes

G122 (fragment/set layer unreachable from operator shell). The feature economy layer could be tested in unit tests but invisible to operators running the binary. CLI exposure is the accountability surface: an operator can inspect any atom's fragment availability before paying.

## Dependencies

Sprint 169, Sprint 171
