# Sprint 165 — Fragment DHT storage

**Date:** 2026-12-11
**Status:** 🔲 Planned

## Goal

Store and retrieve shards via the existing Kademlia DHT. Without this, fragments are only local — the availability guarantee requires that shards live across multiple nodes so no single node becomes a choke point.

## Background

- `urace-p2p/src/kademlia.rs` — `KademliaTable` with `store(key, value)` / `get(key)` operations
- `urace-state/src/feature_index.rs` — existing DHT-backed feature storage pattern (Sprint 103/G103); same `dht_key_for_feature()` sha256 key derivation pattern applies here
- Sprint 164 creates `fragment.rs` with `FeatureFragment`

## Changes required

### New file: `core/crates/urace-exchange/src/fragment_store.rs`

```rust
pub struct FragmentStore {
    dht: Arc<KademliaTable>,
}

impl FragmentStore {
    pub fn store_shard(&self, frag: &FeatureFragment) -> Result<(), StoreError>
    // key = sha256("shard:" + fragment_id), value = JSON-serialized shard_data

    pub fn retrieve_shard(
        &self,
        atom_id: &str,
        shard_index: u8,
    ) -> Result<Option<FeatureFragment>, StoreError>

    pub fn retrieve_shards_for_atom(
        &self,
        atom_id: &str,
        total: u8,
    ) -> Vec<FeatureFragment>
    // collects all available shards; partial results are valid — caller decides threshold
}

pub enum StoreError {
    DhtUnavailable,
    SerializationFailed,
}
```

### `core/crates/urace-exchange/src/lib.rs`

Export `fragment_store` module and re-export `FragmentStore`, `StoreError`.

## Acceptance criteria

```sh
cargo test -p urace-exchange -- fragment_store
cargo test --workspace
```

Store 3 shards, retrieve by atom_id, reconstruct.

## What this closes

G115 (fragments local-only; no distributed availability). Local-only shards mean the operator who originally fragmented the atom is the only availability source — a network partition or node restart would make the atom permanently unrecoverable. DHT storage distributes shards across the routing table so reconstruction is possible from any threshold-satisfying subset of DHT participants.

## Dependencies

Sprint 164
