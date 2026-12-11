//! DHT feature search integration tests — Sprint 150.

use std::sync::{Arc, Mutex};
use urace_p2p::kademlia::KademliaTable;
use urace_state::feature_index::{dht_key_for_feature, FeatureIndex, FeatureIndexEntry};

fn make_entry(feature_id: &str, capability: &str, owner: &str) -> FeatureIndexEntry {
    FeatureIndexEntry {
        feature_id: feature_id.into(),
        capability_tag: capability.into(),
        owner_peer_id: owner.into(),
        fingerprint: "aabbcc".into(),
        registered_at_unix: 1_000_000.0,
        borrow_count: 0,
    }
}

/// Appending with a DHT stores the entry under the correct key.
#[test]
fn feature_dht_store_on_append() {
    let dir = tempfile::tempdir().unwrap();
    let idx = FeatureIndex::open(dir.path().join("feature_index.jsonl"));
    let entry = make_entry("feat-search-1", "rust-codegen", "peer-xyz");
    let dht = Arc::new(Mutex::new(KademliaTable::new("test-node")));

    idx.append_with_dht(&entry, Some(&dht)).unwrap();

    // Local JSONL populated.
    let listed = idx.list();
    assert_eq!(listed.len(), 1);

    // DHT populated under the correct key.
    let key = dht_key_for_feature("feat-search-1");
    let raw = dht.lock().unwrap().get(&key).map(|s| s.to_owned());
    assert!(raw.is_some(), "DHT must contain the feature entry");

    let parsed: FeatureIndexEntry = serde_json::from_str(&raw.unwrap()).unwrap();
    assert_eq!(parsed.feature_id, "feat-search-1");
    assert_eq!(parsed.owner_peer_id, "peer-xyz");
}

/// Seeding DHT with an entry then looking it up returns the correct feature.
#[test]
fn feature_search_returns_dht_results() {
    let mut dht = KademliaTable::new("searcher");
    let entry = make_entry("feat-found", "python-codegen", "peer-owner");
    let key = dht_key_for_feature("feat-found");
    let value = serde_json::to_string(&entry).unwrap();
    dht.store(&key, &value);

    // Look up the entry by its feature_id key.
    let result = dht.get(&key);
    assert!(result.is_some(), "DHT must return the stored entry");

    let retrieved: FeatureIndexEntry = serde_json::from_str(result.unwrap()).unwrap();
    assert_eq!(retrieved.feature_id, "feat-found");
    assert_eq!(retrieved.capability_tag, "python-codegen");
    assert_eq!(retrieved.owner_peer_id, "peer-owner");
}
