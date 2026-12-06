# Sprint 101 — Feature index P2P searchable via DHT

**Date:** 2026-12-06
**Status:** Planned

## Goal

A borrower node can query a Kademlia DHT key `"feature:<capability_tag>"` to discover which peers publish that feature. The result is a list of `(peer_id, bid_usd)` pairs that can be used directly in routing without a full bid broadcast.

## Background

Kademlia DHT store/lookup is a standard DHT operation: `STORE key → [peer_id, ...]` and `FIND_VALUE key → values`. The `KademliaTable` in `kademlia.rs` handles routing table operations but its `STORE`/`FIND_VALUE` wire messages may or may not be implemented.

`AssetAnnouncement` gossip (Sprint 88) is a push-based discovery. DHT store is a pull-based alternative that scales better with more peers (gossip floods; DHT routes).

Sprint 93 creates `feature_index.jsonl` as a local index. Sprint 101 makes the index queryable network-wide via DHT.

## Gap

1. No `KademliaMessage::Store { key, value }` or `KademliaMessage::FindValue { key }` variant.
2. No DHT store call when an asset is registered.
3. No DHT lookup in `route_task` before gossip/bid-broadcast.
4. DHT operations are absent from the existing transport layer.

## Changes required

### `core/crates/urace-p2p/src/transport.rs`

Add `KademliaMessage` variants:
```rust
Store { key: String, value: String, transaction_id: String },
FindValue { key: String, transaction_id: String },
FindValueResponse { key: String, value: Option<String>, transaction_id: String },
```

### `core/crates/urace-p2p/src/kademlia.rs`

Add `KademliaTable::store(key: &str, value: &str)` and `KademliaTable::get(key: &str) -> Option<String>` backed by an in-memory `DashMap<String, String>`.

The store is best-effort (in-memory only for now — no persistence). Persistence is a Tier 4 enhancement.

### `core/crates/urace-p2p/src/p2p_service.rs`

After `AssetRegistry::register` succeeds, store to DHT:
```rust
let dht_key = format!("feature:{}", capability_tag);
let dht_value = serde_json::json!({ "peer_id": "daemon", "bid_usd": self.config.sell_price }).to_string();
routing_table.write().store(&dht_key, &dht_value);
// Propagate store to K closest peers via Store message.
```

In `route_task`, before bid broadcast, try DHT lookup:
```rust
let dht_key = format!("feature:{}", task_type);
if let Some(value) = routing_table.read().get(&dht_key) {
    // Parse and use directly if bid_usd < direct_usd.
}
```

### `core/crates/urace-p2p/tests/dht_feature_lookup.rs` (new)

```
1. Create KademliaTable with in-memory DHT store.
2. Store "feature:planning" → { peer_id: "peer-b", bid_usd: 0.005 }.
3. Get "feature:planning".
4. Assert value returned and peer_id == "peer-b".
```

## Acceptance criteria

```sh
cargo test -p urace-p2p -- dht_feature_lookup_roundtrip
cargo test  # workspace green
```

## Dependencies

Sprint 88 (gossip asset announcement), Sprint 72 (asset registry)
