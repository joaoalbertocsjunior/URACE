//! Local result cache — avoids re-executing identical prompts.
//!
//! # Design
//! - Key: `sha256(prompt)` hex string.
//! - Entries expire after `ttl_secs` seconds.
//! - The cache is bounded at `max_entries`; oldest entries are evicted on overflow.
//! - Persistence: each new entry is appended to `state/result_cache.jsonl` as a
//!   single JSON line.  On startup the caller may call `load_from_jsonl` to
//!   rebuild the in-memory store from disk.
//!
//! # Savings impact
//! A cache hit saves 100% of the LLM cost for that task. This is the first
//! layer in the compound savings stack.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// A single cached result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedResult {
    /// The prompt hash this entry was stored under.
    pub prompt_hash: String,
    /// The LLM output text.
    pub output: String,
    /// USD cost of the original execution.
    pub cost_usd: f64,
    /// Unix timestamp (seconds) when the entry was created.
    pub cached_at: u64,
}

/// Local in-memory result cache with optional JSONL persistence.
pub struct ResultCache {
    store: HashMap<String, CachedResult>,
    max_entries: usize,
    ttl_secs: u64,
    /// Optional path for append-only persistence.
    persist_path: Option<std::path::PathBuf>,
}

impl ResultCache {
    /// Create a new in-memory result cache with no disk persistence.
    pub fn new(max_entries: usize, ttl_secs: u64) -> Self {
        ResultCache {
            store: HashMap::new(),
            max_entries,
            ttl_secs,
            persist_path: None,
        }
    }

    /// Create a cache that appends new entries to `path`.
    pub fn with_persistence(max_entries: usize, ttl_secs: u64, path: impl AsRef<Path>) -> Self {
        ResultCache {
            store: HashMap::new(),
            max_entries,
            ttl_secs,
            persist_path: Some(path.as_ref().to_path_buf()),
        }
    }

    /// Compute SHA-256 of `prompt` and return the hex string.
    pub fn hash_prompt(prompt: &str) -> String {
        let digest = Sha256::digest(prompt.as_bytes());
        hex::encode(digest)
    }

    /// Look up a cached result by its prompt hash.
    ///
    /// Returns `None` if the entry does not exist or has expired.
    pub fn get(&self, prompt_hash: &str) -> Option<&CachedResult> {
        let entry = self.store.get(prompt_hash)?;
        let age_secs = now_secs().saturating_sub(entry.cached_at);
        if age_secs > self.ttl_secs {
            return None;
        }
        Some(entry)
    }

    /// Store a new result.
    ///
    /// If the cache is full the oldest entry (by `cached_at`) is evicted first.
    /// The entry is also appended to the persistence file if one is configured.
    pub fn put(&mut self, prompt_hash: &str, output: String, cost_usd: f64) {
        // Evict expired entries first to free space.
        self.evict_expired();

        // If still full, evict the oldest entry.
        if self.store.len() >= self.max_entries {
            let oldest_key = self
                .store
                .iter()
                .min_by_key(|(_, v)| v.cached_at)
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest_key {
                self.store.remove(&k);
            }
        }

        let entry = CachedResult {
            prompt_hash: prompt_hash.to_owned(),
            output,
            cost_usd,
            cached_at: now_secs(),
        };

        // Append to persistence file (append-only; failures are logged, not fatal).
        if let Some(ref path) = self.persist_path {
            if let Ok(line) = serde_json::to_string(&entry) {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = writeln!(file, "{}", line);
                }
            }
        }

        self.store.insert(prompt_hash.to_owned(), entry);
    }

    /// Remove all entries whose age exceeds `ttl_secs`.
    pub fn evict_expired(&mut self) {
        let now = now_secs();
        self.store
            .retain(|_, v| now.saturating_sub(v.cached_at) <= self.ttl_secs);
    }

    /// Reload entries from a JSONL file, skipping expired and invalid lines.
    ///
    /// Call this once at startup to warm the in-memory cache from disk.
    /// Returns the number of entries loaded.
    pub fn load_from_jsonl(&mut self, path: impl AsRef<Path>) -> usize {
        let path = path.as_ref();
        let file = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(_) => return 0, // file doesn't exist yet — not an error
        };

        let now = now_secs();
        let mut loaded = 0usize;

        for line in BufReader::new(file).lines().map_while(Result::ok) {
            if let Ok(entry) = serde_json::from_str::<CachedResult>(&line) {
                // Skip expired entries on load.
                if now.saturating_sub(entry.cached_at) > self.ttl_secs {
                    continue;
                }
                self.store.insert(entry.prompt_hash.clone(), entry);
                loaded += 1;
            }
        }
        loaded
    }

    /// Number of live (non-expired) entries currently in the cache.
    pub fn len(&self) -> usize {
        let now = now_secs();
        self.store
            .values()
            .filter(|v| now.saturating_sub(v.cached_at) <= self.ttl_secs)
            .count()
    }

    /// True if there are no live entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_and_get() {
        let mut cache = ResultCache::new(10, 3600);
        let hash = ResultCache::hash_prompt("hello world");
        cache.put(&hash, "output text".into(), 0.01);
        let r = cache.get(&hash).unwrap();
        assert_eq!(r.output, "output text");
        assert!((r.cost_usd - 0.01).abs() < 1e-10);
    }

    #[test]
    fn get_missing_returns_none() {
        let cache = ResultCache::new(10, 3600);
        assert!(cache.get("nonexistent").is_none());
    }

    #[test]
    fn evict_expired_removes_old_entries() {
        let mut cache = ResultCache::new(10, 0); // 0s TTL → immediately expired
        let hash = ResultCache::hash_prompt("test");
        // Manually insert a stale entry.
        cache.store.insert(
            hash.clone(),
            CachedResult {
                prompt_hash: hash.clone(),
                output: "old".into(),
                cost_usd: 0.0,
                cached_at: 0, // epoch 0 — ancient
            },
        );
        cache.evict_expired();
        assert!(cache.store.is_empty());
    }

    #[test]
    fn bounded_cache_evicts_oldest() {
        // Use a very long TTL so entries don't expire during the test.
        let ttl = 86_400u64; // 24 hours
        let mut cache = ResultCache::new(2, ttl);
        let h1 = ResultCache::hash_prompt("prompt-1");
        let h2 = ResultCache::hash_prompt("prompt-2");
        let h3 = ResultCache::hash_prompt("prompt-3");
        // Insert into store directly with controlled timestamps relative to now.
        let now = now_secs();
        cache.store.insert(
            h1.clone(),
            CachedResult {
                prompt_hash: h1.clone(),
                output: "1".into(),
                cost_usd: 0.0,
                cached_at: now - 100,
            },
        );
        cache.store.insert(
            h2.clone(),
            CachedResult {
                prompt_hash: h2.clone(),
                output: "2".into(),
                cost_usd: 0.0,
                cached_at: now - 50,
            },
        );
        // Adding a third should evict the oldest (h1, cached_at = now - 100).
        cache.put(&h3, "3".into(), 0.0);
        assert!(
            !cache.store.contains_key(&h1),
            "h1 should have been evicted"
        );
        assert!(cache.store.contains_key(&h2), "h2 should remain");
        assert!(cache.store.contains_key(&h3), "h3 should be present");
    }

    #[test]
    fn hash_prompt_is_deterministic() {
        let h1 = ResultCache::hash_prompt("same input");
        let h2 = ResultCache::hash_prompt("same input");
        assert_eq!(h1, h2);
        assert_eq!(h1.len(), 64); // hex SHA-256
    }

    #[test]
    fn persistence_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.jsonl");

        let mut cache = ResultCache::with_persistence(10, 3600, &path);
        let hash = ResultCache::hash_prompt("persist me");
        cache.put(&hash, "output".into(), 0.005);
        drop(cache);

        // Reload from disk.
        let mut cache2 = ResultCache::with_persistence(10, 3600, &path);
        let loaded = cache2.load_from_jsonl(&path);
        assert_eq!(loaded, 1);
        let r = cache2.get(&hash).unwrap();
        assert_eq!(r.output, "output");
    }
}
