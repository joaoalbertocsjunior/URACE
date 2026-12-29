//! M67 — Per-peer network-level rate limiting across all message types.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

pub const NET_RATE_MESSAGES_PER_SEC: usize = 100;
pub const NET_RATE_WINDOW_SECS: u64 = 1;
pub const NET_RATE_WINDOW_MS: u64 = NET_RATE_WINDOW_SECS * 1_000;

/// Default maximum bytes per second per peer (1 MiB/s).
pub const NET_RATE_BYTES_PER_SEC: usize = 1_048_576;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageClass {
    Gossip,
    Routing,
    Data,
    Control,
}

/// Per-peer sliding-window entry: timestamp + byte size.
#[derive(Debug, Clone)]
struct WindowEntry {
    timestamp_ms: u64,
    byte_len: usize,
}

/// Per-peer sliding-window network rate limiter.
///
/// Enforces two independent limits per peer:
/// - Message count: max `limit_per_sec` messages per 1-second window.
/// - Bandwidth: max `bytes_per_sec` bytes per 1-second window.
///
/// A message is blocked if EITHER limit is exceeded.
pub struct NetRateLimiter {
    /// peer_id -> `VecDeque<WindowEntry>`
    windows: HashMap<String, VecDeque<WindowEntry>>,
    limit_per_sec: usize,
    bytes_per_sec: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetRateResult {
    Allowed,
    RateLimited {
        peer_id: String,
        messages_in_window: usize,
    },
    BandwidthLimited {
        peer_id: String,
        bytes_in_window: usize,
    },
}

impl NetRateLimiter {
    pub fn new(limit_per_sec: usize) -> Self {
        NetRateLimiter {
            windows: HashMap::new(),
            limit_per_sec,
            bytes_per_sec: NET_RATE_BYTES_PER_SEC,
        }
    }

    pub fn new_with_bandwidth(limit_per_sec: usize, bytes_per_sec: usize) -> Self {
        NetRateLimiter {
            windows: HashMap::new(),
            limit_per_sec,
            bytes_per_sec,
        }
    }

    pub fn default_limiter() -> Self {
        Self::new(NET_RATE_MESSAGES_PER_SEC)
    }

    fn evict(window: &mut VecDeque<WindowEntry>, now_ms: u64) {
        let cutoff = now_ms.saturating_sub(NET_RATE_WINDOW_MS);
        while let Some(front) = window.front() {
            if front.timestamp_ms < cutoff {
                window.pop_front();
            } else {
                break;
            }
        }
    }

    /// Sliding 1-second window check for a message of `byte_len` bytes.
    /// `now_ms` is current time in milliseconds.
    pub fn check_and_record(&mut self, peer_id: &str, now_ms: u64) -> NetRateResult {
        self.check_and_record_bytes(peer_id, now_ms, 0)
    }

    /// Sliding 1-second window check with explicit byte size.
    pub fn check_and_record_bytes(
        &mut self,
        peer_id: &str,
        now_ms: u64,
        byte_len: usize,
    ) -> NetRateResult {
        let window = self.windows.entry(peer_id.to_string()).or_default();
        Self::evict(window, now_ms);

        let msg_count = window.len();
        let total_bytes: usize = window.iter().map(|e| e.byte_len).sum();

        if msg_count >= self.limit_per_sec {
            return NetRateResult::RateLimited {
                peer_id: peer_id.to_string(),
                messages_in_window: msg_count,
            };
        }

        if byte_len > 0 && total_bytes + byte_len > self.bytes_per_sec {
            return NetRateResult::BandwidthLimited {
                peer_id: peer_id.to_string(),
                bytes_in_window: total_bytes,
            };
        }

        window.push_back(WindowEntry {
            timestamp_ms: now_ms,
            byte_len,
        });
        NetRateResult::Allowed
    }

    /// Reset all recorded messages for a peer (e.g., after re-authentication).
    pub fn reset_peer(&mut self, peer_id: &str) {
        self.windows.remove(peer_id);
    }
}

impl Default for NetRateLimiter {
    fn default() -> Self {
        Self::new(NET_RATE_MESSAGES_PER_SEC)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_messages_within_limit_allowed() {
        let mut limiter = NetRateLimiter::new(5);
        let now = 1_000_000u64;
        for i in 0..5 {
            let r = limiter.check_and_record("peer-A", now + i as u64);
            assert_eq!(
                r,
                NetRateResult::Allowed,
                "message {} should be allowed",
                i + 1
            );
        }
    }

    #[test]
    fn test_messages_beyond_limit_blocked() {
        let mut limiter = NetRateLimiter::new(3);
        let now = 2_000_000u64;
        for _ in 0..3 {
            limiter.check_and_record("peer-B", now);
        }
        let r = limiter.check_and_record("peer-B", now);
        match r {
            NetRateResult::RateLimited {
                peer_id,
                messages_in_window,
            } => {
                assert_eq!(peer_id, "peer-B");
                assert_eq!(messages_in_window, 3);
            }
            _ => panic!("4th message should be rate-limited"),
        }
    }

    #[test]
    fn test_different_peers_independent() {
        let mut limiter = NetRateLimiter::new(2);
        let now = 3_000_000u64;
        limiter.check_and_record("peer-C", now);
        limiter.check_and_record("peer-C", now + 1);
        let r = limiter.check_and_record("peer-D", now);
        assert_eq!(r, NetRateResult::Allowed);
    }

    #[test]
    fn test_window_slides_and_unblocks() {
        let mut limiter = NetRateLimiter::new(2);
        let t0 = 5_000_000u64;
        limiter.check_and_record("peer-E", t0);
        limiter.check_and_record("peer-E", t0 + 10);
        assert!(matches!(
            limiter.check_and_record("peer-E", t0 + 50),
            NetRateResult::RateLimited { .. }
        ));
        let t1 = t0 + NET_RATE_WINDOW_MS + 1;
        let r = limiter.check_and_record("peer-E", t1);
        assert_eq!(r, NetRateResult::Allowed, "window should have slid");
    }

    #[test]
    fn test_reset_peer_clears_window() {
        let mut limiter = NetRateLimiter::new(1);
        let now = 7_000_000u64;
        limiter.check_and_record("peer-F", now);
        assert!(matches!(
            limiter.check_and_record("peer-F", now + 1),
            NetRateResult::RateLimited { .. }
        ));
        limiter.reset_peer("peer-F");
        let r = limiter.check_and_record("peer-F", now + 2);
        assert_eq!(r, NetRateResult::Allowed);
    }

    #[test]
    fn test_bandwidth_limit_blocks_oversized_message() {
        // 100 msg/sec, 1000 bytes/sec
        let mut limiter = NetRateLimiter::new_with_bandwidth(100, 1_000);
        let now = 9_000_000u64;
        // First 600-byte message: allowed (600 < 1000)
        let r = limiter.check_and_record_bytes("peer-G", now, 600);
        assert_eq!(r, NetRateResult::Allowed);
        // Second 600-byte message: total 1200 > 1000 → bandwidth limited
        let r = limiter.check_and_record_bytes("peer-G", now + 1, 600);
        assert!(
            matches!(r, NetRateResult::BandwidthLimited { .. }),
            "should be bandwidth limited: {:?}",
            r
        );
    }

    #[test]
    fn test_bandwidth_zero_len_bypasses_bandwidth_check() {
        let mut limiter = NetRateLimiter::new_with_bandwidth(100, 1_000);
        let now = 10_000_000u64;
        // 10 messages with zero byte_len — not bandwidth limited
        for i in 0..10u64 {
            let r = limiter.check_and_record_bytes("peer-H", now + i, 0);
            assert_eq!(r, NetRateResult::Allowed);
        }
    }
}
