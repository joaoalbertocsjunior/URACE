//! DHT-backed shard storage for feature atom fragments.
//!
//! Each shard is stored under a deterministic key derived from its fragment ID,
//! distributed across the Kademlia routing table so reconstruction is possible
//! from any threshold-satisfying subset of DHT participants.

use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::fragment::{shard_fragment_id, FeatureFragment};
use urace_p2p::kademlia::KademliaTable;

pub struct FragmentStore {
    dht: Arc<Mutex<KademliaTable>>,
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("DHT lock unavailable")]
    DhtUnavailable,
    #[error("serialization failed: {0}")]
    SerializationFailed(String),
}

impl FragmentStore {
    pub fn new(dht: Arc<Mutex<KademliaTable>>) -> Self {
        Self { dht }
    }

    /// Store a shard in the DHT. Key = sha256("shard:" + fragment_id).
    pub fn store_shard(&self, frag: &FeatureFragment) -> Result<(), StoreError> {
        let key = dht_key_for_shard(&frag.fragment_id);
        let value = serde_json::to_string(frag)
            .map_err(|e| StoreError::SerializationFailed(e.to_string()))?;
        self.dht
            .lock()
            .map_err(|_| StoreError::DhtUnavailable)?
            .store(&key, &value);
        Ok(())
    }

    /// Retrieve a single shard by atom_id + shard_index. Returns None if not in DHT.
    pub fn retrieve_shard(
        &self,
        atom_id: &str,
        shard_index: u8,
    ) -> Result<Option<FeatureFragment>, StoreError> {
        let fragment_id = shard_fragment_id(atom_id, shard_index);
        let key = dht_key_for_shard(&fragment_id);
        let guard = self.dht.lock().map_err(|_| StoreError::DhtUnavailable)?;
        match guard.get(&key) {
            None => Ok(None),
            Some(raw) => {
                let frag: FeatureFragment = serde_json::from_str(raw)
                    .map_err(|e| StoreError::SerializationFailed(e.to_string()))?;
                Ok(Some(frag))
            }
        }
    }

    /// Collect all available shards for an atom. Partial results are valid and
    /// returned without error — the caller decides whether the count meets the
    /// threshold before calling `reconstruct_atom_gated()`. This is intentional:
    /// the DHT cannot guarantee all N shards are reachable at any given moment,
    /// so availability is best-effort and the threshold check is the enforcement.
    pub fn retrieve_shards_for_atom(&self, atom_id: &str, total: u8) -> Vec<FeatureFragment> {
        (1u8..=total)
            .filter_map(|idx| self.retrieve_shard(atom_id, idx).ok().flatten())
            .collect()
    }
}

/// DHT key for a shard: sha256("shard:" + fragment_id) as lowercase hex.
fn dht_key_for_shard(fragment_id: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"shard:");
    h.update(fragment_id.as_bytes());
    hex::encode(h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fragment::fragment_atom;

    fn make_store() -> FragmentStore {
        let table = KademliaTable::new("test-node");
        FragmentStore::new(Arc::new(Mutex::new(table)))
    }

    #[test]
    fn fragment_store_round_trip() {
        let store = make_store();
        let data = b"feature-atom-payload-for-dht-test";
        let frags = fragment_atom("atom-dht-1", data, 3, 2);

        for f in &frags {
            store.store_shard(f).unwrap();
        }

        // Retrieve all 3 and reconstruct.
        let retrieved = store.retrieve_shards_for_atom("atom-dht-1", 3);
        assert_eq!(retrieved.len(), 3);

        let recovered = crate::fragment::reconstruct_atom(&retrieved).unwrap();
        assert_eq!(recovered, data);
    }

    #[test]
    fn fragment_store_partial_retrieval() {
        let store = make_store();
        let data = b"partial-availability-test";
        let frags = fragment_atom("atom-dht-2", data, 5, 3);

        // Only store shards 1, 3, 5 — skip 2 and 4.
        store.store_shard(&frags[0]).unwrap();
        store.store_shard(&frags[2]).unwrap();
        store.store_shard(&frags[4]).unwrap();

        let retrieved = store.retrieve_shards_for_atom("atom-dht-2", 5);
        assert_eq!(retrieved.len(), 3, "only stored shards should be returned");

        // Threshold is 3; 3 available shards must reconstruct.
        let recovered = crate::fragment::reconstruct_atom(&retrieved).unwrap();
        assert_eq!(recovered, data);
    }

    #[test]
    fn retrieve_absent_shard_returns_none() {
        let store = make_store();
        let result = store.retrieve_shard("no-such-atom", 1).unwrap();
        assert!(result.is_none());
    }
}
