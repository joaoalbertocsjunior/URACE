# Sprint 150 — DHT feature search activation

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Wire `feature_index.rs` `append()` to also call `kademlia.store(feature_id, capability_tags_json)` when P2P is active. Implement `urace feature search <query>` as a Kademlia `find_value()` lookup returning `{feature_id, owner_peer_id, capability}` tuples.

## Background

`urace-state/src/feature_index.rs` has `open()`, `append()`, `list()`, and `increment_borrow_count()` operating on a local JSONL file. `urace-p2p/src/kademlia.rs` (842 lines) has `store()` and `find_value()` for DHT key-value storage. The two are entirely disconnected.

Sprint 101 (DHT-searchable feature index) was deferred Post-MVP. With Cycle 9 live network available, the DHT is reachable and `store()` / `find_value()` can be exercised for real cross-node discovery rather than local-only listing.

The key space: `sha256("feature:" + feature_id)` → `{feature_id, owner_peer_id, capability_tags: Vec<String>}` serialized as JSON.

## Changes required

### `core/crates/urace-state/src/feature_index.rs`

Extend `FeatureIndex` to hold an optional `Arc<Mutex<KademliaTable>>`:

```rust
pub fn append_with_dht(
    &mut self,
    entry: FeatureEntry,
    dht: Option<&Arc<Mutex<KademliaTable>>>,
) -> Result<()> {
    self.append(entry.clone())?;
    if let Some(dht) = dht {
        let key = dht_key_for_feature(&entry.feature_id);
        let value = serde_json::to_vec(&entry)?;
        dht.lock().unwrap().store(key, value);
    }
    Ok(())
}
```

### `core/crates/urace/src/main.rs` (or `cli/feature.rs`)

New subcommand `urace feature search <query>`:

```
FeatureSearch { query: String }
```

Handler calls `kademlia.find_value(dht_key_for_query(&query))`, deserializes results, prints table of `feature_id | owner_peer_id | capability`.

## Acceptance criteria

```sh
cargo test -p urace-state -- feature_dht_store_on_append
cargo test -p urace -- feature_search_returns_dht_results
cargo test --workspace
```

`feature_dht_store_on_append`: appends a feature with a mock DHT, asserts `store()` was called with correct key.
`feature_search_returns_dht_results`: seeds DHT with one entry, calls search, asserts it appears in output.

## What this closes

`urace-state/src/feature_index.rs` appends to a local JSONL file. `urace-p2p/src/kademlia.rs` has `store()` and `find_value()` for DHT key-value storage. These two are entirely disconnected — a node cannot discover what capabilities another node has published without the gossip path. Sprint 150 wires `append()` to call `kademlia.store()` and adds `urace feature search` to query it. Cross-node feature discovery becomes non-gossip-dependent.

## Dependencies

Sprints 121–127 (live DHT), Sprint 93 (feature index ledger), Sprint 120
