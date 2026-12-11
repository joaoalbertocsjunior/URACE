use std::collections::HashMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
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
    pub fn open(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn append(&self, entry: &FeatureIndexEntry) -> Result<(), std::io::Error> {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        let line = serde_json::to_string(entry)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        writeln!(f, "{line}")
    }

    pub fn increment_borrow_count(&self, feature_id: &str) -> Result<(), std::io::Error> {
        let current = self.list();
        let borrow_count = current
            .iter()
            .find(|e| e.feature_id == feature_id)
            .map(|e| e.borrow_count + 1)
            .unwrap_or(1);
        // Build a minimal entry with the updated count; non-count fields carry forward.
        if let Some(existing) = current.iter().find(|e| e.feature_id == feature_id) {
            let updated = FeatureIndexEntry {
                borrow_count,
                ..existing.clone()
            };
            self.append(&updated)
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("feature_id {feature_id} not found in index"),
            ))
        }
    }

    /// Append an entry and, when `dht` is supplied, also store it in the Kademlia DHT.
    ///
    /// DHT key: `sha256("feature:" + feature_id)` hex string.
    /// DHT value: JSON-serialized `FeatureIndexEntry`.
    pub fn append_with_dht(
        &self,
        entry: &FeatureIndexEntry,
        dht: Option<&Arc<Mutex<urace_p2p::kademlia::KademliaTable>>>,
    ) -> Result<(), std::io::Error> {
        self.append(entry)?;
        if let Some(dht) = dht {
            let key = dht_key_for_feature(&entry.feature_id);
            let value = serde_json::to_string(entry)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            if let Ok(mut table) = dht.lock() {
                table.store(&key, &value);
            }
        }
        Ok(())
    }

    /// Return the current state of each feature: last entry per feature_id wins.
    pub fn list(&self) -> Vec<FeatureIndexEntry> {
        let raw = match std::fs::read_to_string(&self.path) {
            Ok(r) => r,
            Err(_) => return vec![],
        };
        let mut by_id: HashMap<String, FeatureIndexEntry> = HashMap::new();
        for line in raw.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<FeatureIndexEntry>(line) {
                by_id.insert(entry.feature_id.clone(), entry);
            }
        }
        let mut out: Vec<FeatureIndexEntry> = by_id.into_values().collect();
        out.sort_by(|a, b| a.registered_at_unix.partial_cmp(&b.registered_at_unix).unwrap_or(std::cmp::Ordering::Equal));
        out
    }
}

/// Compute the DHT key for a feature: `sha256("feature:" + feature_id)` as hex.
pub fn dht_key_for_feature(feature_id: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"feature:");
    h.update(feature_id.as_bytes());
    hex::encode(h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn feature_index_append_and_list() {
        let dir = TempDir::new().unwrap();
        let idx = FeatureIndex::open(dir.path().join("feature_index.jsonl"));

        let e1 = FeatureIndexEntry {
            feature_id: "feat-1".into(),
            capability_tag: "code".into(),
            owner_peer_id: "daemon".into(),
            fingerprint: "abc123".into(),
            registered_at_unix: 1_000_000.0,
            borrow_count: 0,
        };
        idx.append(&e1).unwrap();

        let e2 = FeatureIndexEntry {
            feature_id: "feat-2".into(),
            capability_tag: "docs".into(),
            owner_peer_id: "daemon".into(),
            fingerprint: "def456".into(),
            registered_at_unix: 1_000_001.0,
            borrow_count: 0,
        };
        idx.append(&e2).unwrap();

        let entries = idx.list();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].feature_id, "feat-1");

        idx.increment_borrow_count("feat-1").unwrap();
        let after = idx.list();
        let f1 = after.iter().find(|e| e.feature_id == "feat-1").unwrap();
        assert_eq!(f1.borrow_count, 1);
    }

    #[test]
    fn feature_dht_store_on_append() {
        use urace_p2p::kademlia::KademliaTable;

        let dir = TempDir::new().unwrap();
        let idx = FeatureIndex::open(dir.path().join("feature_index.jsonl"));

        let entry = FeatureIndexEntry {
            feature_id: "feat-dht-1".into(),
            capability_tag: "code-gen".into(),
            owner_peer_id: "peer-abc".into(),
            fingerprint: "aabbcc".into(),
            registered_at_unix: 2_000_000.0,
            borrow_count: 0,
        };

        let dht = Arc::new(Mutex::new(KademliaTable::new("test-node")));
        idx.append_with_dht(&entry, Some(&dht)).unwrap();

        // Local JSONL must have the entry.
        let listed = idx.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].feature_id, "feat-dht-1");

        // DHT must have the entry under the correct key.
        let key = dht_key_for_feature("feat-dht-1");
        let stored = dht.lock().unwrap().get(&key).map(|s| s.to_owned());
        assert!(stored.is_some(), "DHT must contain the feature entry");

        let parsed: FeatureIndexEntry = serde_json::from_str(&stored.unwrap()).unwrap();
        assert_eq!(parsed.feature_id, "feat-dht-1");
        assert_eq!(parsed.owner_peer_id, "peer-abc");
    }
}
