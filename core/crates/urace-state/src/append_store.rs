/// Generic append-only JSONL store trait.
///
/// Implementors write entries to persistent storage and replay them on `list_entries`.
/// The constraint that nothing is ever deleted or mutated mirrors the ledger append-only invariant.
pub trait AppendStore<T> {
    fn append_entry(&self, entry: &T) -> Result<(), std::io::Error>;
    fn list_entries(&self) -> Vec<T>;
}

use serde::{de::DeserializeOwned, Serialize};
use std::io::Write as _;
use std::path::PathBuf;

/// File-backed JSONL implementation of `AppendStore<T>`.
///
/// One JSON object per line; `list_entries` replays all lines from the beginning.
pub struct JsonlStore<T> {
    path: PathBuf,
    _phantom: std::marker::PhantomData<T>,
}

impl<T: Serialize + DeserializeOwned> JsonlStore<T> {
    pub fn open(path: PathBuf) -> Self {
        Self {
            path,
            _phantom: std::marker::PhantomData,
        }
    }

    pub fn append(&self, entry: &T) -> Result<(), std::io::Error> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        let line = serde_json::to_string(entry)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        writeln!(f, "{line}")
    }

    pub fn list(&self) -> Vec<T> {
        let raw = match std::fs::read_to_string(&self.path) {
            Ok(r) => r,
            Err(_) => return vec![],
        };
        let mut out = Vec::new();
        for line in raw.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<T>(line) {
                out.push(entry);
            }
        }
        out
    }
}

impl<T: Serialize + DeserializeOwned> AppendStore<T> for JsonlStore<T> {
    fn append_entry(&self, entry: &T) -> Result<(), std::io::Error> {
        self.append(entry)
    }

    fn list_entries(&self) -> Vec<T> {
        self.list()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    use tempfile::TempDir;

    #[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
    struct TestEntry {
        id: u32,
        label: String,
    }

    #[test]
    fn jsonl_store_append_and_list() {
        let dir = TempDir::new().unwrap();
        let store: JsonlStore<TestEntry> = JsonlStore::open(dir.path().join("test.jsonl"));

        store
            .append(&TestEntry {
                id: 1,
                label: "alpha".into(),
            })
            .unwrap();
        store
            .append(&TestEntry {
                id: 2,
                label: "beta".into(),
            })
            .unwrap();

        let entries = store.list();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, 1);
        assert_eq!(entries[1].label, "beta");
    }

    #[test]
    fn jsonl_store_via_trait_object() {
        let dir = TempDir::new().unwrap();
        let store: Box<dyn AppendStore<TestEntry>> =
            Box::new(JsonlStore::open(dir.path().join("trait.jsonl")));

        store
            .append_entry(&TestEntry {
                id: 42,
                label: "trait".into(),
            })
            .unwrap();
        let list = store.list_entries();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, 42);
    }

    #[test]
    fn jsonl_store_empty_on_missing_file() {
        let dir = TempDir::new().unwrap();
        let store: JsonlStore<TestEntry> = JsonlStore::open(dir.path().join("missing.jsonl"));
        assert!(store.list().is_empty());
    }

    #[test]
    fn jsonl_store_creates_parent_dirs() {
        let dir = TempDir::new().unwrap();
        let store: JsonlStore<TestEntry> =
            JsonlStore::open(dir.path().join("deep/nested/store.jsonl"));
        store
            .append(&TestEntry {
                id: 7,
                label: "nested".into(),
            })
            .unwrap();
        let entries = store.list();
        assert_eq!(entries.len(), 1);
    }
}
