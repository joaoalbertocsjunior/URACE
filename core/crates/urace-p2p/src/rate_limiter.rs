//! Phase 3-C: Per-peer token-bucket rate limiter (Bittensor rate-limiting adaptation).
//!
//! Each peer has a `TokenBucket` that refills at `refill_rate` tokens/second up to
//! `capacity`. A task submission consumes 1 token. When the bucket is empty the peer
//! is rate-limited and their request is queued or rejected.
//!
//! # Key invariants
//! - Buckets refill lazily on each `consume()` call (no background thread).
//! - `PeerRateLimiter` is `Send + Sync` via interior `Mutex`.
//! - Unknown peers get a fresh bucket with the default parameters on first access.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::time::Instant;

/// Default token bucket capacity (burst headroom = 10 tasks).
pub const DEFAULT_BUCKET_CAPACITY: f64 = 10.0;

/// Default refill rate: 1 token per second (1 task/sec sustained).
pub const DEFAULT_REFILL_RATE: f64 = 1.0;

/// Per-peer token bucket.
///
/// Tokens represent task slots. `consume(cost)` drains `cost` tokens; if fewer
/// than `cost` tokens are available the call fails. Tokens refill at `refill_rate`
/// tokens/second up to `capacity`.
pub struct TokenBucket {
    capacity: f64,
    tokens: f64,
    refill_rate: f64,
    last_refill: Instant,
}

impl TokenBucket {
    pub fn new(capacity: f64, refill_rate: f64) -> Self {
        TokenBucket {
            capacity,
            tokens: capacity, // start full
            refill_rate,
            last_refill: Instant::now(),
        }
    }

    /// Refill tokens based on elapsed time since last refill.
    fn refill(&mut self) {
        let elapsed = self.last_refill.elapsed().as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.refill_rate).min(self.capacity);
        self.last_refill = Instant::now();
    }

    /// Attempt to consume `cost` tokens. Returns `true` if successful.
    pub fn consume(&mut self, cost: f64) -> bool {
        self.refill();
        if self.tokens >= cost {
            self.tokens -= cost;
            true
        } else {
            false
        }
    }

    /// Current token level after refill (does not modify state).
    pub fn available(&mut self) -> f64 {
        self.refill();
        self.tokens
    }
}

/// Result of a rate-limit check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RateLimitResult {
    Allowed,
    RateLimited { peer_id: String },
}

impl RateLimitResult {
    pub fn is_allowed(&self) -> bool {
        matches!(self, RateLimitResult::Allowed)
    }
}

/// Per-peer rate limiter backed by token buckets.
///
/// Thread-safe: all state is behind a `Mutex`. New peers are admitted with
/// default bucket parameters on first access.
pub struct PeerRateLimiter {
    buckets: Mutex<HashMap<String, TokenBucket>>,
    capacity: f64,
    refill_rate: f64,
}

impl PeerRateLimiter {
    /// Create with default capacity (10) and refill rate (1/s).
    pub fn new() -> Self {
        PeerRateLimiter::with_params(DEFAULT_BUCKET_CAPACITY, DEFAULT_REFILL_RATE)
    }

    /// Create with explicit capacity and refill rate.
    pub fn with_params(capacity: f64, refill_rate: f64) -> Self {
        PeerRateLimiter {
            buckets: Mutex::new(HashMap::new()),
            capacity,
            refill_rate,
        }
    }

    /// Attempt to consume 1 task slot for `peer_id`.
    /// Returns `Allowed` if the bucket had tokens, `RateLimited` otherwise.
    pub fn check(&self, peer_id: &str) -> RateLimitResult {
        self.check_cost(peer_id, 1.0)
    }

    /// Attempt to consume `cost` task slots for `peer_id`.
    pub fn check_cost(&self, peer_id: &str, cost: f64) -> RateLimitResult {
        let mut buckets = self.buckets.lock();
        let bucket = buckets.entry(peer_id.to_owned()).or_insert_with(|| {
            TokenBucket::new(self.capacity, self.refill_rate)
        });
        if bucket.consume(cost) {
            RateLimitResult::Allowed
        } else {
            RateLimitResult::RateLimited { peer_id: peer_id.to_owned() }
        }
    }

    /// Current token level for `peer_id` (0.0 for unknown peers).
    pub fn available_tokens(&self, peer_id: &str) -> f64 {
        let mut buckets = self.buckets.lock();
        match buckets.get_mut(peer_id) {
            Some(b) => b.available(),
            None => 0.0,
        }
    }

    /// Remove the bucket for `peer_id` (e.g. after peer is ejected).
    pub fn remove(&self, peer_id: &str) {
        self.buckets.lock().remove(peer_id);
    }
}

impl Default for PeerRateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_bucket_allows_up_to_capacity() {
        let limiter = PeerRateLimiter::with_params(3.0, 0.0); // no refill
        assert!(limiter.check("peer-a").is_allowed());
        assert!(limiter.check("peer-a").is_allowed());
        assert!(limiter.check("peer-a").is_allowed());
        // 4th request exhausts bucket.
        let result = limiter.check("peer-a");
        assert_eq!(result, RateLimitResult::RateLimited { peer_id: "peer-a".into() });
    }

    #[test]
    fn independent_peers_have_independent_buckets() {
        let limiter = PeerRateLimiter::with_params(1.0, 0.0);
        assert!(limiter.check("peer-a").is_allowed());
        // peer-a exhausted, but peer-b is fresh.
        assert!(limiter.check("peer-b").is_allowed());
        assert_eq!(
            limiter.check("peer-a"),
            RateLimitResult::RateLimited { peer_id: "peer-a".into() }
        );
    }

    #[test]
    fn rate_limited_result_has_correct_peer_id() {
        let limiter = PeerRateLimiter::with_params(0.0, 0.0); // no capacity
        let result = limiter.check("peer-x");
        assert_eq!(result, RateLimitResult::RateLimited { peer_id: "peer-x".into() });
    }

    #[test]
    fn remove_resets_bucket() {
        let limiter = PeerRateLimiter::with_params(1.0, 0.0);
        assert!(limiter.check("peer-r").is_allowed());
        // Exhausted; remove to reset.
        limiter.remove("peer-r");
        // Fresh bucket on next access.
        assert!(limiter.check("peer-r").is_allowed());
    }

    #[test]
    fn cost_greater_than_capacity_always_rate_limited() {
        let limiter = PeerRateLimiter::with_params(5.0, 0.0);
        // cost=10 exceeds capacity=5.
        let result = limiter.check_cost("peer-y", 10.0);
        assert_eq!(result, RateLimitResult::RateLimited { peer_id: "peer-y".into() });
    }
}
