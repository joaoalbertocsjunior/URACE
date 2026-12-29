//! M26 — Message replay protection: reject duplicate message IDs within a TTL window.
//! Extended with cryptographic nonce binding to prevent replay of re-encoded messages.

use std::collections::HashMap;

pub const REPLAY_WINDOW_SECS: u64 = 300; // 5-minute replay window

/// Replay guard tracking message IDs and nonces within a sliding TTL window.
pub struct ReplayGuard {
    seen: HashMap<String, u64>,        // msg_id -> first_seen_unix
    seen_nonces: HashMap<String, u64>, // nonce_hex -> first_seen_unix
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayResult {
    Fresh,
    Replay {
        first_seen_unix: u64,
    },
    NonceReplay {
        nonce_hex: String,
        first_seen_unix: u64,
    },
}

impl ReplayGuard {
    pub fn new() -> Self {
        ReplayGuard {
            seen: HashMap::new(),
            seen_nonces: HashMap::new(),
        }
    }

    /// Check and register a message ID.
    ///
    /// Returns `Replay` if the ID was already seen within the window.
    /// Evicts entries older than `REPLAY_WINDOW_SECS` before checking.
    pub fn check(&mut self, msg_id: &str, now_unix: u64) -> ReplayResult {
        self.evict_expired(now_unix);

        if let Some(&first) = self.seen.get(msg_id) {
            return ReplayResult::Replay {
                first_seen_unix: first,
            };
        }

        self.seen.insert(msg_id.to_string(), now_unix);
        ReplayResult::Fresh
    }

    /// Check and register a cryptographic nonce.
    ///
    /// Returns `NonceReplay` if the nonce was already seen within the window.
    /// Nonces are 32-byte values encoded as 64-char lowercase hex strings.
    /// A nonce replay indicates an adversary replaying a re-encoded message
    /// (same content, different msg_id).
    pub fn check_nonce(&mut self, nonce_hex: &str, now_unix: u64) -> ReplayResult {
        self.evict_expired(now_unix);

        if let Some(&first) = self.seen_nonces.get(nonce_hex) {
            return ReplayResult::NonceReplay {
                nonce_hex: nonce_hex.to_string(),
                first_seen_unix: first,
            };
        }

        self.seen_nonces.insert(nonce_hex.to_string(), now_unix);
        ReplayResult::Fresh
    }

    /// Check both msg_id and optional nonce. Returns the first failure found.
    ///
    /// If `nonce_hex` is provided, both the msg_id and the nonce must be fresh.
    /// This is the recommended entry point for validating GossipEnvelopes.
    pub fn check_with_nonce(
        &mut self,
        msg_id: &str,
        nonce_hex: Option<&str>,
        now_unix: u64,
    ) -> ReplayResult {
        let id_result = self.check(msg_id, now_unix);
        if id_result != ReplayResult::Fresh {
            return id_result;
        }
        if let Some(nonce) = nonce_hex {
            let nonce_result = self.check_nonce(nonce, now_unix);
            if nonce_result != ReplayResult::Fresh {
                // Undo the msg_id registration since the overall check failed.
                self.seen.remove(msg_id);
                return nonce_result;
            }
        }
        ReplayResult::Fresh
    }

    /// Evict all entries whose first_seen timestamp is outside the window.
    pub fn evict_expired(&mut self, now_unix: u64) {
        let cutoff = now_unix.saturating_sub(REPLAY_WINDOW_SECS);
        self.seen.retain(|_, &mut first_seen| first_seen >= cutoff);
        self.seen_nonces
            .retain(|_, &mut first_seen| first_seen >= cutoff);
    }

    /// Current number of message IDs tracked in the window.
    pub fn seen_count(&self) -> usize {
        self.seen.len()
    }

    /// Current number of nonces tracked in the window.
    pub fn nonce_count(&self) -> usize {
        self.seen_nonces.len()
    }
}

impl Default for ReplayGuard {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_message_is_fresh() {
        let mut guard = ReplayGuard::new();
        let r = guard.check("msg-abc", 1_000);
        assert_eq!(r, ReplayResult::Fresh);
    }

    #[test]
    fn test_same_id_replayed_is_replay() {
        let mut guard = ReplayGuard::new();
        guard.check("msg-dup", 1_000);
        let r = guard.check("msg-dup", 1_100);
        match r {
            ReplayResult::Replay { first_seen_unix } => assert_eq!(first_seen_unix, 1_000),
            _ => panic!("expected Replay"),
        }
    }

    #[test]
    fn test_expired_message_id_treated_as_fresh() {
        let mut guard = ReplayGuard::new();
        let t0 = 5_000u64;
        guard.check("msg-old", t0);
        let t1 = t0 + REPLAY_WINDOW_SECS + 1;
        let r = guard.check("msg-old", t1);
        assert_eq!(
            r,
            ReplayResult::Fresh,
            "expired ID should be treated as fresh"
        );
    }

    #[test]
    fn test_different_ids_are_independent() {
        let mut guard = ReplayGuard::new();
        guard.check("alpha", 1_000);
        let r = guard.check("beta", 1_000);
        assert_eq!(r, ReplayResult::Fresh);
    }

    #[test]
    fn test_seen_count_tracks_entries() {
        let mut guard = ReplayGuard::new();
        assert_eq!(guard.seen_count(), 0);
        guard.check("x", 1_000);
        guard.check("y", 1_001);
        assert_eq!(guard.seen_count(), 2);
    }

    #[test]
    fn test_evict_expired_reduces_count() {
        let mut guard = ReplayGuard::new();
        guard.check("old", 100);
        guard.check("new", 1_000);
        guard.evict_expired(100 + REPLAY_WINDOW_SECS + 1);
        assert_eq!(guard.seen_count(), 1);
    }

    // ── Nonce binding tests ───────────────────────────────────────────────────

    #[test]
    fn fresh_nonce_allowed() {
        let mut guard = ReplayGuard::new();
        let nonce = "a".repeat(64); // 64-char hex
        let r = guard.check_nonce(&nonce, 1_000);
        assert_eq!(r, ReplayResult::Fresh);
        assert_eq!(guard.nonce_count(), 1);
    }

    #[test]
    fn replayed_nonce_rejected() {
        let mut guard = ReplayGuard::new();
        let nonce = "b".repeat(64);
        guard.check_nonce(&nonce, 1_000);
        let r = guard.check_nonce(&nonce, 1_100);
        match r {
            ReplayResult::NonceReplay {
                first_seen_unix, ..
            } => {
                assert_eq!(first_seen_unix, 1_000);
            }
            _ => panic!("expected NonceReplay"),
        }
    }

    #[test]
    fn nonce_expired_becomes_fresh() {
        let mut guard = ReplayGuard::new();
        let nonce = "c".repeat(64);
        guard.check_nonce(&nonce, 100);
        let r = guard.check_nonce(&nonce, 100 + REPLAY_WINDOW_SECS + 1);
        assert_eq!(r, ReplayResult::Fresh);
    }

    #[test]
    fn check_with_nonce_both_fresh_allowed() {
        let mut guard = ReplayGuard::new();
        let r = guard.check_with_nonce("msg-1", Some(&"d".repeat(64)), 1_000);
        assert_eq!(r, ReplayResult::Fresh);
    }

    #[test]
    fn check_with_nonce_id_replay_blocked() {
        let mut guard = ReplayGuard::new();
        guard.check_with_nonce("msg-dup", Some(&"e".repeat(64)), 1_000);
        let r = guard.check_with_nonce("msg-dup", Some(&"f".repeat(64)), 1_100);
        assert!(matches!(r, ReplayResult::Replay { .. }));
    }

    #[test]
    fn check_with_nonce_nonce_replay_reverts_id() {
        let mut guard = ReplayGuard::new();
        let nonce = "0".repeat(64);
        guard.check_with_nonce("msg-first", Some(&nonce), 1_000);
        // Different msg_id but same nonce
        let r = guard.check_with_nonce("msg-second", Some(&nonce), 1_100);
        assert!(matches!(r, ReplayResult::NonceReplay { .. }));
        // msg-second was NOT registered (reverted) — should be Fresh on retry with new nonce
        let r2 = guard.check_with_nonce("msg-second", Some(&"1".repeat(64)), 1_200);
        assert_eq!(r2, ReplayResult::Fresh);
    }

    #[test]
    fn check_with_none_nonce_only_checks_id() {
        let mut guard = ReplayGuard::new();
        let r = guard.check_with_nonce("msg-no-nonce", None, 1_000);
        assert_eq!(r, ReplayResult::Fresh);
        assert_eq!(guard.nonce_count(), 0);
    }
}
