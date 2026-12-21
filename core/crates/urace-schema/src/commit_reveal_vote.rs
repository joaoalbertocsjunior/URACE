//! Commit-reveal voting helpers (G5 — anti-bribery).
//!
//! Votes are committed as `H(vote || salt || peer_id)` and revealed in a
//! second window.  Only revealed votes count toward quorum.
//!
//! Owned here (not in `urace-governance`) to avoid a circular crate dependency:
//! `urace-governance` already depends on `urace-schema`.

use sha2::{Digest, Sha256};

/// Compute the commitment hash for a vote.
///
/// `H(vote_byte || salt || peer_id_bytes)` using SHA-256.
pub fn commit_vote(vote: bool, salt: &[u8; 32], peer_id: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update([vote as u8]);
    h.update(salt);
    h.update(peer_id.as_bytes());
    h.finalize().into()
}

/// Returns `true` iff the given `(vote, salt, peer_id)` triple matches `expected`.
pub fn reveal_vote(vote: bool, salt: &[u8; 32], peer_id: &str, expected: [u8; 32]) -> bool {
    commit_vote(vote, salt, peer_id) == expected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_then_reveal_matches() {
        let salt = [1u8; 32];
        let peer = "alice";
        let hash = commit_vote(true, &salt, peer);
        assert!(reveal_vote(true, &salt, peer, hash));
    }

    #[test]
    fn wrong_vote_does_not_match() {
        let salt = [2u8; 32];
        let peer = "bob";
        let hash = commit_vote(true, &salt, peer);
        assert!(!reveal_vote(false, &salt, peer, hash));
    }

    #[test]
    fn wrong_salt_does_not_match() {
        let salt = [3u8; 32];
        let wrong_salt = [4u8; 32];
        let peer = "carol";
        let hash = commit_vote(true, &salt, peer);
        assert!(!reveal_vote(true, &wrong_salt, peer, hash));
    }

    #[test]
    fn wrong_peer_does_not_match() {
        let salt = [5u8; 32];
        let hash = commit_vote(true, &salt, "dave");
        assert!(!reveal_vote(true, &salt, "eve", hash));
    }
}
