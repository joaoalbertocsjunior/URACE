//! 19-D: Authority periodic peer re-validation.
//!
//! `PeerRevalidator` tracks each admitted peer alongside the policy version
//! under which it was admitted. When the current policy version advances,
//! `check_all()` identifies peers whose cached version differs from the current
//! one AND whose authority re-check fails, so they can be evicted.

use std::collections::HashMap;

/// Tracks admitted peers and their admission policy version.
pub struct PeerRevalidator {
    /// peer_id → (admitted_epoch, policy_version_at_admission)
    admitted: HashMap<String, (u64, u64)>,
}

impl PeerRevalidator {
    pub fn new() -> Self {
        PeerRevalidator {
            admitted: HashMap::new(),
        }
    }

    /// Register a peer as admitted under `policy_version` at `epoch`.
    pub fn register(&mut self, peer_id: String, epoch: u64, policy_version: u64) {
        self.admitted.insert(peer_id, (epoch, policy_version));
    }

    /// Check all admitted peers against `current_policy_version`.
    ///
    /// Returns the peer IDs of peers that:
    /// 1. Were admitted under a policy version different from `current_policy_version`, AND
    /// 2. `resolve_fn(&peer_id)` returns `false` (authority re-check fails).
    ///
    /// Peers whose cached policy version already matches the current version are
    /// not re-validated (no policy change to enforce).
    pub fn check_all(
        &self,
        current_policy_version: u64,
        resolve_fn: &dyn Fn(&str) -> bool,
    ) -> Vec<String> {
        self.admitted
            .iter()
            .filter_map(|(peer_id, &(_epoch, cached_version))| {
                if cached_version == current_policy_version {
                    return None; // policy unchanged — no re-validation needed
                }
                if !resolve_fn(peer_id) {
                    Some(peer_id.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    /// Update the stored policy version for a peer (e.g. after successful re-validation).
    pub fn update_policy_version(&mut self, peer_id: &str, new_version: u64) {
        if let Some(entry) = self.admitted.get_mut(peer_id) {
            entry.1 = new_version;
        }
    }
}

impl Default for PeerRevalidator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_under_old_policy_flagged_when_resolve_fails() {
        let mut rv = PeerRevalidator::new();
        rv.register("peer-a".to_owned(), 1, 1);
        // Current policy = 2, peer was admitted under policy 1; resolve fails.
        let evict = rv.check_all(2, &|_| false);
        assert_eq!(evict, vec!["peer-a".to_owned()]);
    }

    #[test]
    fn peer_under_current_policy_not_flagged() {
        let mut rv = PeerRevalidator::new();
        rv.register("peer-b".to_owned(), 1, 5);
        // Current policy = 5 matches admission version — no re-validation needed.
        let evict = rv.check_all(5, &|_| false);
        assert!(evict.is_empty(), "current-policy peer must not be flagged");
    }

    #[test]
    fn check_all_with_always_true_resolve_evicts_nobody() {
        let mut rv = PeerRevalidator::new();
        rv.register("peer-c".to_owned(), 1, 1);
        rv.register("peer-d".to_owned(), 2, 1);
        // resolve always returns true → all pass re-validation.
        let evict = rv.check_all(2, &|_| true);
        assert!(
            evict.is_empty(),
            "all peers pass when resolve_fn=always_true"
        );
    }

    #[test]
    fn update_policy_version_prevents_subsequent_flag() {
        let mut rv = PeerRevalidator::new();
        rv.register("peer-e".to_owned(), 1, 1);
        // Flagged under policy 2.
        let evict = rv.check_all(2, &|_| false);
        assert_eq!(evict.len(), 1);
        // Update the peer's cached version.
        rv.update_policy_version("peer-e", 2);
        // Now no longer flagged.
        let evict2 = rv.check_all(2, &|_| false);
        assert!(
            evict2.is_empty(),
            "after version update peer should not be re-flagged"
        );
    }
}
