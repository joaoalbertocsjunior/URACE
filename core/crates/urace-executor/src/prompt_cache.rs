//! PromptCache — SHA-256-keyed, TTL-based, LRU-eviction cache for executor prompts.
//!
//! Identical prompts submitted within the TTL window return the cached result
//! immediately, skipping the LLM call. Blocking-risk results are never cached.
//!
//! # Parameters
//! - `capacity`: maximum number of entries before LRU eviction.
//! - `ttl_secs`: maximum age of a cached entry in seconds.
//!
//! # Cache skip policy
//! An entry is NOT written to cache if `RiskLevel::is_blocking()` is true for
//! the result — high-risk or critical results must always be re-evaluated.

use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use crate::RiskLevel;

/// A single cache entry.
#[derive(Debug, Clone)]
pub struct CacheEntry {
    pub output: Option<String>,
    pub success: bool,
    pub security_risk: RiskLevel,
    inserted_at: Instant,
}

impl CacheEntry {
    fn is_expired(&self, ttl: Duration) -> bool {
        self.inserted_at.elapsed() > ttl
    }
}

/// SHA-256-keyed prompt result cache with TTL and LRU eviction.
pub struct PromptCache {
    capacity: usize,
    ttl: Duration,
    store: HashMap<[u8; 32], CacheEntry>,
    /// LRU order: front = most recently used, back = least recently used.
    lru: VecDeque<[u8; 32]>,
}

impl PromptCache {
    pub fn new(capacity: usize, ttl_secs: u64) -> Self {
        PromptCache {
            capacity,
            ttl: Duration::from_secs(ttl_secs),
            store: HashMap::with_capacity(capacity),
            lru: VecDeque::with_capacity(capacity),
        }
    }

    /// Compute the cache key for a prompt string (SHA-256).
    pub fn key(prompt: &str) -> [u8; 32] {
        Sha256::digest(prompt.as_bytes()).into()
    }

    /// Look up a cached result for `prompt`.
    ///
    /// Returns `None` if not found, expired, or the entry has a blocking risk level.
    /// Moves the entry to the front of the LRU list on hit.
    pub fn get(&mut self, prompt: &str) -> Option<&CacheEntry> {
        let k = Self::key(prompt);
        // Remove expired entry before returning.
        if let Some(entry) = self.store.get(&k) {
            if entry.is_expired(self.ttl) || entry.security_risk.is_blocking() {
                self.store.remove(&k);
                self.lru.retain(|x| x != &k);
                return None;
            }
        }
        if self.store.contains_key(&k) {
            // Move to front (most recently used).
            self.lru.retain(|x| x != &k);
            self.lru.push_front(k);
            self.store.get(&k)
        } else {
            None
        }
    }

    /// Insert a result for `prompt`.
    ///
    /// Skips insertion if `risk.is_blocking()` — blocking results must never be cached.
    /// Evicts the least recently used entry if at capacity.
    pub fn insert(
        &mut self,
        prompt: &str,
        success: bool,
        output: Option<String>,
        security_risk: RiskLevel,
    ) {
        if security_risk.is_blocking() {
            return;
        }
        let k = Self::key(prompt);

        if self.store.contains_key(&k) {
            self.lru.retain(|x| x != &k);
        } else if self.store.len() >= self.capacity {
            // Evict LRU entry.
            if let Some(evict_key) = self.lru.pop_back() {
                self.store.remove(&evict_key);
            }
        }

        self.store.insert(
            k,
            CacheEntry {
                output,
                success,
                security_risk,
                inserted_at: Instant::now(),
            },
        );
        self.lru.push_front(k);
    }

    /// Current number of live (non-expired) entries.
    pub fn len(&self) -> usize {
        self.store.len()
    }

    pub fn is_empty(&self) -> bool {
        self.store.is_empty()
    }

    /// Evict all entries that have exceeded the TTL.
    pub fn evict_expired(&mut self) {
        let ttl = self.ttl;
        let expired_keys: Vec<[u8; 32]> = self
            .store
            .iter()
            .filter(|(_, e)| e.is_expired(ttl))
            .map(|(k, _)| *k)
            .collect();
        for k in expired_keys {
            self.store.remove(&k);
            self.lru.retain(|x| x != &k);
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_hit_on_same_prompt() {
        let mut cache = PromptCache::new(10, 60);
        cache.insert("hello", true, Some("world".to_owned()), RiskLevel::Safe);
        let entry = cache.get("hello");
        assert!(entry.is_some());
        assert_eq!(entry.unwrap().output.as_deref(), Some("world"));
    }

    #[test]
    fn cache_miss_for_unknown_prompt() {
        let mut cache = PromptCache::new(10, 60);
        assert!(cache.get("unknown").is_none());
    }

    #[test]
    fn blocking_risk_not_cached() {
        let mut cache = PromptCache::new(10, 60);
        cache.insert(
            "dangerous",
            true,
            Some("output".to_owned()),
            RiskLevel::High,
        );
        assert!(
            cache.get("dangerous").is_none(),
            "High risk must not be cached"
        );

        cache.insert("crit", true, Some("x".to_owned()), RiskLevel::Critical);
        assert!(
            cache.get("crit").is_none(),
            "Critical risk must not be cached"
        );
    }

    #[test]
    fn non_blocking_risks_are_cached() {
        let mut cache = PromptCache::new(10, 60);
        cache.insert("low", true, Some("ok".to_owned()), RiskLevel::Low);
        assert!(cache.get("low").is_some());
        cache.insert("medium", true, Some("ok".to_owned()), RiskLevel::Medium);
        assert!(cache.get("medium").is_some());
    }

    #[test]
    fn lru_eviction_on_capacity() {
        let mut cache = PromptCache::new(2, 60);
        cache.insert("a", true, None, RiskLevel::Safe);
        cache.insert("b", true, None, RiskLevel::Safe);
        // "a" is least recently used; "c" should evict it.
        cache.insert("c", true, None, RiskLevel::Safe);
        assert!(cache.get("a").is_none(), "LRU entry 'a' should be evicted");
        assert!(cache.get("b").is_some());
        assert!(cache.get("c").is_some());
    }

    #[test]
    fn zero_ttl_expires_immediately() {
        let mut cache = PromptCache::new(10, 0);
        cache.insert("x", true, None, RiskLevel::Safe);
        // With TTL=0, any elapsed time should expire the entry.
        // Sleep briefly to ensure elapsed > 0.
        std::thread::sleep(std::time::Duration::from_millis(1));
        assert!(cache.get("x").is_none(), "TTL=0 entry should be expired");
    }

    #[test]
    fn evict_expired_clears_entries() {
        let mut cache = PromptCache::new(10, 0);
        cache.insert("y", true, None, RiskLevel::Safe);
        std::thread::sleep(std::time::Duration::from_millis(1));
        cache.evict_expired();
        assert!(cache.is_empty());
    }

    #[test]
    fn key_is_deterministic() {
        let k1 = PromptCache::key("test prompt");
        let k2 = PromptCache::key("test prompt");
        assert_eq!(k1, k2);
        let k3 = PromptCache::key("different prompt");
        assert_ne!(k1, k3);
    }
}
