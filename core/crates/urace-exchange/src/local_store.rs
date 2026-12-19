//! File-backed capability store for solo/offline mode.
//!
//! Serialises a `HashMap<String, Capability>` as JSON; writes are atomic via
//! write-to-temp-then-rename so a crash mid-write never corrupts the file.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};

use crate::capability_model::{Capability, CapabilityId};

// ── LocalCapabilityStore ──────────────────────────────────────────────────────

/// Persistent file-backed store for `Capability` values.
///
/// All public methods are safe to call from multiple threads; the internal
/// `Mutex` serialises concurrent reads and writes to the same file.
pub struct LocalCapabilityStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl LocalCapabilityStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock: Mutex::new(()),
        }
    }

    /// Default path: `$HOME/.urace/capabilities.json`.
    pub fn default_path() -> PathBuf {
        dirs_or_home().join(".urace").join("capabilities.json")
    }

    /// Upsert `capability` into the store (insert or replace by id).
    ///
    /// The write is atomic: the JSON is first written to a sibling `.tmp`
    /// file and then renamed over the target so a crash mid-write leaves the
    /// previous state intact.
    pub fn save(&self, capability: &Capability) -> Result<(), LocalStoreError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());

        let mut map = read_map(&self.path)?;
        map.insert(capability.id.0.clone(), capability.clone());
        write_map_atomic(&self.path, &map)
    }

    /// Load all capabilities.  Returns an empty `Vec` if the file does not exist.
    pub fn load_all(&self) -> Result<Vec<Capability>, LocalStoreError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());

        let map = read_map(&self.path)?;
        Ok(map.into_values().collect())
    }

    /// Remove the capability with the given `id`.  No-op if it is absent.
    pub fn remove(&self, id: &CapabilityId) -> Result<(), LocalStoreError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());

        let mut map = read_map(&self.path)?;
        map.remove(&id.0);
        write_map_atomic(&self.path, &map)
    }

    /// Return all capabilities whose `descriptor.name` contains `name` as a substring.
    ///
    /// The match is case-sensitive; callers that need case-insensitive search
    /// should normalise before calling.
    pub fn find_by_name(&self, name: &str) -> Result<Vec<Capability>, LocalStoreError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());

        let map = read_map(&self.path)?;
        Ok(map
            .into_values()
            .filter(|cap| cap.descriptor.name.contains(name))
            .collect())
    }
}

// ── Internal helpers ──────────────────────────────────────────────────────────

type StoreMap = HashMap<String, Capability>;

/// Read the JSON map from `path`.  Returns an empty map if the file is absent.
fn read_map(path: &Path) -> Result<StoreMap, LocalStoreError> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(HashMap::new()),
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
        Err(e) => Err(LocalStoreError::Io(e)),
    }
}

/// Write `map` to `path` atomically via a sibling `.tmp` file.
fn write_map_atomic(path: &Path, map: &StoreMap) -> Result<(), LocalStoreError> {
    // Ensure parent directory exists.
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let tmp_path = path.with_extension("tmp");
    let json = serde_json::to_string_pretty(map)?;
    std::fs::write(&tmp_path, json)?;
    std::fs::rename(&tmp_path, path)?;
    Ok(())
}

fn dirs_or_home() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp"))
}

// ── Error ─────────────────────────────────────────────────────────────────────

#[derive(Debug, thiserror::Error)]
pub enum LocalStoreError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability_model::{CapabilityLifecycle, SemanticDescriptor};
    use tempfile::NamedTempFile;

    fn make_capability(id: &str, name: &str) -> Capability {
        Capability {
            id: CapabilityId::new(id),
            descriptor: SemanticDescriptor {
                name: name.to_owned(),
                version: "1.0.0".to_owned(),
                coordinates: vec![],
                contracts: vec![],
            },
            lifecycle: CapabilityLifecycle::Proposed,
            fragments: vec![],
            authority_ref: "auth-test".to_owned(),
        }
    }

    /// Create a `NamedTempFile` and return its path, keeping the handle alive
    /// so the file is not deleted while the test runs.
    fn temp_store() -> (LocalCapabilityStore, NamedTempFile) {
        let tmp = NamedTempFile::new().unwrap();
        // Start with an empty file so the initial `read_to_string` succeeds;
        // the store treats "not found" as empty, but on some platforms
        // `NamedTempFile::new` creates the file — that's fine.
        let store = LocalCapabilityStore::new(tmp.path());
        (store, tmp)
    }

    #[test]
    fn test_save_and_reload() {
        let (store, tmp) = temp_store();
        let cap = make_capability("cap-1", "text-tokenizer");

        store.save(&cap).unwrap();

        // New store instance pointing at the same file — simulates a process restart.
        let store2 = LocalCapabilityStore::new(tmp.path());
        let loaded = store2.load_all().unwrap();

        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, cap.id);
        assert_eq!(loaded[0].descriptor.name, "text-tokenizer");
    }

    #[test]
    fn test_remove_then_reload() {
        let (store, tmp) = temp_store();
        let cap = make_capability("cap-2", "embedder");
        store.save(&cap).unwrap();

        store.remove(&cap.id).unwrap();

        let store2 = LocalCapabilityStore::new(tmp.path());
        let loaded = store2.load_all().unwrap();
        assert!(loaded.is_empty());
    }

    #[test]
    fn test_find_by_name_substring() {
        let (store, _tmp) = temp_store();
        let cap_a = make_capability("cap-3", "rust-formatter");
        let cap_b = make_capability("cap-4", "python-linter");

        store.save(&cap_a).unwrap();
        store.save(&cap_b).unwrap();

        let results = store.find_by_name("rust").unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, cap_a.id);

        let no_match = store.find_by_name("go-vet").unwrap();
        assert!(no_match.is_empty());
    }
}
