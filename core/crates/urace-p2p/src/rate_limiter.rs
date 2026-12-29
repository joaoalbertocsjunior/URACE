//! Phase 3-C: Per-peer GCRA rate limiter backed by `governor`.
//!
//! Replaces the hand-rolled token-bucket with `governor::RateLimiter::dashmap`,
//! which uses the GCRA (Generic Cell Rate Algorithm) — mathematically superior
//! to a token bucket for burst control (no burst hoarding).
//!
//! # Key invariants
//! - Limiters are keyed per peer_id via an internal `DashMap` — `Send + Sync`.
//! - Unknown peers get a fresh cell on first access.
//! - `with_params(capacity, refill_rate)` maps `capacity` → burst, `refill_rate`
//!   → cells/second; both are clamped to a minimum of 1.

use governor::{clock::DefaultClock, state::keyed::DashMapStateStore, Quota, RateLimiter};
use std::num::NonZeroU32;

/// Default burst headroom (10 tasks).
pub const DEFAULT_BUCKET_CAPACITY: f64 = 10.0;

/// Default sustained rate: 1 task per second.
pub const DEFAULT_REFILL_RATE: f64 = 1.0;

type KeyedLimiter = RateLimiter<String, DashMapStateStore<String>, DefaultClock>;

fn make_quota(capacity: f64, refill_rate: f64) -> Quota {
    let burst = NonZeroU32::new(capacity.max(1.0) as u32).unwrap_or(NonZeroU32::MIN);
    let rate = NonZeroU32::new(refill_rate.max(1.0) as u32).unwrap_or(NonZeroU32::MIN);
    Quota::per_second(rate).allow_burst(burst)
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

/// Per-peer GCRA rate limiter.
pub struct PeerRateLimiter {
    inner: KeyedLimiter,
}

impl PeerRateLimiter {
    pub fn new() -> Self {
        Self::with_params(DEFAULT_BUCKET_CAPACITY, DEFAULT_REFILL_RATE)
    }

    pub fn with_params(capacity: f64, refill_rate: f64) -> Self {
        PeerRateLimiter {
            inner: RateLimiter::dashmap(make_quota(capacity, refill_rate)),
        }
    }

    /// Attempt to consume 1 task slot for `peer_id`.
    pub fn check(&self, peer_id: &str) -> RateLimitResult {
        match self.inner.check_key(&peer_id.to_owned()) {
            Ok(_) => RateLimitResult::Allowed,
            Err(_) => RateLimitResult::RateLimited {
                peer_id: peer_id.to_owned(),
            },
        }
    }

    /// Attempt to consume `cost` task slots for `peer_id` (cost rounded up to nearest integer).
    pub fn check_cost(&self, peer_id: &str, cost: f64) -> RateLimitResult {
        let n = NonZeroU32::new(cost.ceil().max(1.0) as u32).unwrap_or(NonZeroU32::MIN);
        match self.inner.check_key_n(&peer_id.to_owned(), n) {
            Ok(_) => RateLimitResult::Allowed,
            Err(_) => RateLimitResult::RateLimited {
                peer_id: peer_id.to_owned(),
            },
        }
    }

    /// Remove the bucket entry for `peer_id`.
    ///
    /// Governor keyed limiters retain state until it expires naturally; this is
    /// a no-op kept for API compatibility. Ejected peers will simply be
    /// rate-limited until their quota resets.
    pub fn remove(&self, _peer_id: &str) {}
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
    fn fresh_limiter_allows_up_to_burst() {
        // burst=3, rate=1/s — first 3 calls drain the burst, 4th is throttled.
        let limiter = PeerRateLimiter::with_params(3.0, 1.0);
        assert!(limiter.check("peer-a").is_allowed());
        assert!(limiter.check("peer-a").is_allowed());
        assert!(limiter.check("peer-a").is_allowed());
        assert_eq!(
            limiter.check("peer-a"),
            RateLimitResult::RateLimited {
                peer_id: "peer-a".into()
            }
        );
    }

    #[test]
    fn independent_peers_have_independent_cells() {
        let limiter = PeerRateLimiter::with_params(1.0, 1.0);
        assert!(limiter.check("peer-a").is_allowed());
        // peer-a exhausted, but peer-b is fresh.
        assert!(limiter.check("peer-b").is_allowed());
        assert_eq!(
            limiter.check("peer-a"),
            RateLimitResult::RateLimited {
                peer_id: "peer-a".into()
            }
        );
    }

    #[test]
    fn rate_limited_result_has_correct_peer_id() {
        // burst=1; first call succeeds, second is throttled — verify peer_id.
        let limiter = PeerRateLimiter::with_params(1.0, 1.0);
        limiter.check("peer-x"); // drain the single burst cell
        let result = limiter.check("peer-x");
        assert_eq!(
            result,
            RateLimitResult::RateLimited {
                peer_id: "peer-x".into()
            }
        );
    }

    #[test]
    fn cost_greater_than_burst_always_rate_limited() {
        let limiter = PeerRateLimiter::with_params(5.0, 1.0);
        // cost=10 > burst=5 → InsufficientCapacity, never allowed.
        let result = limiter.check_cost("peer-y", 10.0);
        assert_eq!(
            result,
            RateLimitResult::RateLimited {
                peer_id: "peer-y".into()
            }
        );
    }

    #[test]
    fn remove_is_safe_no_op() {
        let limiter = PeerRateLimiter::with_params(1.0, 1.0);
        limiter.check("peer-r");
        limiter.remove("peer-r"); // must not panic
    }
}
