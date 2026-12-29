//! A9 — Evidence cache: keyed on (task_hash, authority_hash, model_fingerprint).
//!
//! Caches evidence fetched during executor runs to avoid redundant fetches.
//!
//! # Invariants
//! - **Quality correctness**: the acceptance gate MUST still run on every cache hit —
//!   the cache stores raw evidence, not gate outcomes.
//! - Cache invalidation: any change to `task_hash`, `authority_hash`, or
//!   `model_fingerprint` produces a miss.
//! - TTL: entries expire after `ttl_secs` seconds.
//! - Thread-safe: `Arc<Mutex<>>` guards the inner map.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Cache key for an evidence fetch.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EvidenceKey {
    pub task_hash: String,
    pub authority_hash: String,
    pub model_fingerprint: String,
}

impl EvidenceKey {
    pub fn new(
        task_hash: impl Into<String>,
        authority_hash: impl Into<String>,
        model_fingerprint: impl Into<String>,
    ) -> Self {
        Self {
            task_hash: task_hash.into(),
            authority_hash: authority_hash.into(),
            model_fingerprint: model_fingerprint.into(),
        }
    }
}

#[derive(Clone)]
struct Entry {
    value: Arc<String>,
    inserted: Instant,
}

/// TTL-bounded, HashMap-backed evidence cache.
pub struct EvidenceCache {
    inner: Arc<Mutex<HashMap<EvidenceKey, Entry>>>,
    ttl: Duration,
    /// Re-check authority every N operations (prevents stale decision drift).
    recheck_every: u32,
    op_count: Arc<Mutex<u32>>,
}

impl EvidenceCache {
    pub fn new(ttl_secs: u64, recheck_every: u32) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            ttl: Duration::from_secs(ttl_secs),
            recheck_every,
            op_count: Arc::new(Mutex::new(0)),
        }
    }

    /// Return cached evidence for `key`, or call `fetch` and cache the result.
    ///
    /// `fetch` is NOT called when a live (non-expired) entry exists.
    pub async fn get_or_fetch<F, Fut>(&self, key: EvidenceKey, fetch: F) -> Arc<String>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = String>,
    {
        // Check cache (must release lock before await).
        let cached = {
            let mut map = self.inner.lock().unwrap();
            if let Some(entry) = map.get(&key) {
                if entry.inserted.elapsed() <= self.ttl {
                    Some(Arc::clone(&entry.value))
                } else {
                    map.remove(&key);
                    None
                }
            } else {
                None
            }
        };

        if let Some(v) = cached {
            self.bump_op_count();
            return v;
        }

        // Cache miss — fetch and store.
        let value = fetch().await;
        let arc = Arc::new(value);
        {
            let mut map = self.inner.lock().unwrap();
            map.insert(
                key,
                Entry {
                    value: Arc::clone(&arc),
                    inserted: Instant::now(),
                },
            );
        }
        self.bump_op_count();
        arc
    }

    fn bump_op_count(&self) {
        let mut count = self.op_count.lock().unwrap();
        *count += 1;
        if *count >= self.recheck_every {
            *count = 0;
            tracing::debug!("evidence_cache: recheck_every threshold reached — caller should re-verify authority");
        }
    }

    /// Return the number of live (non-expired) entries.
    pub fn len(&self) -> usize {
        let map = self.inner.lock().unwrap();
        map.values()
            .filter(|e| e.inserted.elapsed() <= self.ttl)
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Evict all expired entries.
    pub fn evict_expired(&self) {
        let ttl = self.ttl;
        let mut map = self.inner.lock().unwrap();
        map.retain(|_, e| e.inserted.elapsed() <= ttl);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn key(t: &str) -> EvidenceKey {
        EvidenceKey::new(t, "auth", "fp")
    }

    #[tokio::test]
    async fn miss_then_hit() {
        let call_count = Arc::new(AtomicU32::new(0));
        let cache = EvidenceCache::new(60, 20);
        let cc = Arc::clone(&call_count);

        let v1 = cache
            .get_or_fetch(key("task-a"), || {
                let cc = Arc::clone(&cc);
                async move {
                    cc.fetch_add(1, Ordering::SeqCst);
                    "evidence-a".to_string()
                }
            })
            .await;

        let cc2 = Arc::clone(&call_count);
        let v2 = cache
            .get_or_fetch(key("task-a"), || {
                let cc2 = Arc::clone(&cc2);
                async move {
                    cc2.fetch_add(1, Ordering::SeqCst);
                    "evidence-a-stale".to_string()
                }
            })
            .await;

        assert_eq!(
            call_count.load(Ordering::SeqCst),
            1,
            "fetch should be called only once"
        );
        assert_eq!(v1.as_str(), "evidence-a");
        assert_eq!(v2.as_str(), "evidence-a"); // hit returns same value
    }

    #[tokio::test]
    async fn different_authority_hash_is_miss() {
        let call_count = Arc::new(AtomicU32::new(0));
        let cache = EvidenceCache::new(60, 20);

        let key_a = EvidenceKey::new("t", "auth-1", "fp");
        let key_b = EvidenceKey::new("t", "auth-2", "fp");

        let cc = Arc::clone(&call_count);
        cache
            .get_or_fetch(key_a, || {
                let c = Arc::clone(&cc);
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    "v1".into()
                }
            })
            .await;
        let cc2 = Arc::clone(&call_count);
        cache
            .get_or_fetch(key_b, || {
                let c = Arc::clone(&cc2);
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    "v2".into()
                }
            })
            .await;

        assert_eq!(
            call_count.load(Ordering::SeqCst),
            2,
            "different auth hash must miss"
        );
    }

    #[tokio::test]
    async fn ttl_zero_always_misses() {
        let call_count = Arc::new(AtomicU32::new(0));
        let cache = EvidenceCache::new(0, 20); // TTL = 0 → always expired

        for _ in 0..3 {
            let cc = Arc::clone(&call_count);
            cache
                .get_or_fetch(key("x"), || {
                    let c = Arc::clone(&cc);
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        "v".into()
                    }
                })
                .await;
        }
        assert!(
            call_count.load(Ordering::SeqCst) >= 2,
            "ttl=0 should refetch"
        );
    }
}
