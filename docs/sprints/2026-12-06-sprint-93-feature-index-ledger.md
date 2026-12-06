# Sprint 93 — Feature index ledger: JSONL index of all published features

**Date:** 2026-12-06
**Status:** Planned

## Goal

A JSONL file at `state/feature_index.jsonl` maintains an append-only index of all features published by this node. Each entry records `feature_id`, `capability_tag`, `owner_peer_id`, `fingerprint`, `registered_at`, and `borrow_count`. `urace features list` reads the index and prints it.

## Background

`AssetRegistry` in `urace-state/src/asset_registry.rs` already stores features in a JSONL journal. However, the journal format is designed for replay/integrity, not for fast CLI queries. Reading it requires `verify_integrity()` which is an O(N) full scan.

A separate `feature_index.jsonl` is a human-readable, append-only ledger that the CLI can cat/jq without loading the full rust binary. It is NOT the authoritative store (the asset registry journal is) — it is a materialized view for observability.

## Gap

1. No `feature_index.jsonl` file exists.
2. No `urace features list` subcommand.
3. No `urace features show <feature_id>` subcommand.
4. The asset registry's internal journal is not human-readable (binary HMAC-chained format).

## Changes required

### `core/crates/urace-state/src/feature_index.rs` (new)

```rust
pub struct FeatureIndexEntry {
    pub feature_id: String,
    pub capability_tag: String,
    pub owner_peer_id: String,
    pub fingerprint: String,
    pub registered_at_unix: f64,
    pub borrow_count: u64,
}

pub struct FeatureIndex {
    path: PathBuf,
}

impl FeatureIndex {
    pub fn open(path: PathBuf) -> Self
    pub fn append(&self, entry: &FeatureIndexEntry) -> Result<(), std::io::Error>
    pub fn increment_borrow_count(&self, feature_id: &str) -> Result<(), std::io::Error>
    pub fn list(&self) -> Vec<FeatureIndexEntry>  // read-only scan
}
```

The index is append-only: `increment_borrow_count` appends a new entry with `borrow_count` incremented rather than mutating the original row. Readers take the last entry per `feature_id` as the current state.

### `core/crates/urace-state/src/lib.rs`

Export `FeatureIndex` and `FeatureIndexEntry`.

### `core/crates/urace/src/runtime_loop/mod.rs` — `LoopContext`

Add `feature_index: Arc<FeatureIndex>` field. Open in `LoopContext::new` at `state/feature_index.jsonl`.

### `core/crates/urace/src/runtime_loop/work_dispatch.rs`

After `registry.register(...)` succeeds:
```rust
let entry = FeatureIndexEntry { feature_id, capability_tag, owner_peer_id: "daemon", fingerprint, registered_at_unix: now_unix(), borrow_count: 0 };
let _ = ctx.feature_index.append(&entry);
```

After a P2P borrow (serve side):
```rust
let _ = ctx.feature_index.increment_borrow_count(&cached.feature_id);
```

### `core/crates/urace/src/cli.rs`

Add `Commands::Features { cmd: FeaturesCommands }`.

### `core/crates/urace/src/main.rs`

Add `handle_features(root, cmd, json)`:
- `FeaturesCommands::List` → reads `feature_index.jsonl`, prints table.
- `FeaturesCommands::Show { feature_id }` → reads and filters.

## Acceptance criteria

```sh
# After a goal completes with p2p_sell_enabled:
cat ~/.urace/state/feature_index.jsonl | jq .
# → at least one entry

urace features list
# → table with feature_id | capability | borrow_count

cargo test -p urace-state -- feature_index_append_and_list
cargo test  # workspace green
```

## Dependencies

Sprint 72 (asset registry), Sprint 65 (UCR balance CLI)
