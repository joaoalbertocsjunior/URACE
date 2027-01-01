//! E7 — `PaidBuyerRegistry`: persistent per-user ban on MetaOnly re-mint.
//!
//! Every `BorrowedRequired` settlement records the buyer against the feature
//! hash they paid for. Once recorded, the mint gate refuses any MetaOnly
//! (free-rail) mint of the same `feature_hash` under the same `buyer`
//! pubkey. This closes the specific laundering loop "pay once on Required,
//! then re-mint on MetaOnly forever".
//!
//! Persistence is handled by the caller: the registry is `Serialize` /
//! `Deserialize` so it can be checkpointed next to other economic state.
//! It survives restart and SPIFFE id rotation (the caller keeps the same
//! pubkey mapping). Entries clear only via [`clear_feature`] which is
//! called by the SunsetEvent path (E10).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_types::EconomyScope;

/// Content-addressed hash of a feature artifact.
pub type FeatureHash = String;

/// Public key of a user (buyer / minter). Stable across SPIFFE rotation.
pub type UserPubkey = String;

/// Persistent ledger of paid-buyer bans, keyed by feature hash.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaidBuyerRegistry {
    /// `feature_hash → set of buyer pubkeys that have paid via BorrowedRequired`.
    bans: BTreeMap<FeatureHash, BTreeSet<UserPubkey>>,
}

/// Errors surfaced by the paid-buyer mint gate.
#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum PaidBuyerError {
    /// Buyer previously paid for this feature on the Required rail, so a
    /// MetaOnly mint of the same feature is rejected as laundering.
    #[error(
        "laundering banned: {buyer} already paid for feature {feature_hash} via BorrowedRequired"
    )]
    LaunderingBanned {
        feature_hash: FeatureHash,
        buyer: UserPubkey,
    },
}

impl PaidBuyerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a paid-buyer ban. Idempotent — repeat calls are no-ops.
    ///
    /// Call this once per `BorrowedRequired` settlement, keyed by the
    /// feature hash the buyer paid for.
    pub fn record_paid_buyer(
        &mut self,
        feature_hash: impl Into<FeatureHash>,
        buyer: impl Into<UserPubkey>,
    ) {
        self.bans
            .entry(feature_hash.into())
            .or_default()
            .insert(buyer.into());
    }

    /// Return `true` iff `buyer` has an active ban against `feature_hash`.
    pub fn is_banned(&self, feature_hash: &str, buyer: &str) -> bool {
        self.bans
            .get(feature_hash)
            .is_some_and(|set| set.contains(buyer))
    }

    /// Drop every ban for `feature_hash`. Only the SunsetEvent path
    /// (E10) is allowed to invoke this; no other code path should.
    pub fn clear_feature(&mut self, feature_hash: &str) {
        self.bans.remove(feature_hash);
    }

    /// Count distinct features with at least one ban (for metrics / audit).
    pub fn banned_feature_count(&self) -> usize {
        self.bans.len()
    }

    /// Total distinct ban entries across all features.
    pub fn total_ban_count(&self) -> usize {
        self.bans.values().map(BTreeSet::len).sum()
    }
}

/// E7 mint gate: refuse a MetaOnly mint when `buyer` has already paid for
/// `feature_hash` on the Required rail. Required-rail mints pass through
/// unchanged — the ban only closes the free-rail re-mint loop.
pub fn check_paid_buyer_mint_gate(
    registry: &PaidBuyerRegistry,
    scope: EconomyScope,
    feature_hash: &str,
    buyer: &str,
) -> Result<(), PaidBuyerError> {
    match scope {
        EconomyScope::Required => Ok(()),
        EconomyScope::MetaOnly => {
            if registry.is_banned(feature_hash, buyer) {
                Err(PaidBuyerError::LaunderingBanned {
                    feature_hash: feature_hash.to_owned(),
                    buyer: buyer.to_owned(),
                })
            } else {
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e7_record_and_query_ban() {
        let mut reg = PaidBuyerRegistry::new();
        assert!(!reg.is_banned("feat-a", "alice"));
        reg.record_paid_buyer("feat-a", "alice");
        assert!(reg.is_banned("feat-a", "alice"));
        assert!(!reg.is_banned("feat-a", "bob"));
        assert!(!reg.is_banned("feat-b", "alice"));
    }

    #[test]
    fn e7_record_is_idempotent() {
        let mut reg = PaidBuyerRegistry::new();
        reg.record_paid_buyer("feat-a", "alice");
        reg.record_paid_buyer("feat-a", "alice");
        assert_eq!(reg.total_ban_count(), 1);
    }

    #[test]
    fn e7_required_mint_never_blocked() {
        let mut reg = PaidBuyerRegistry::new();
        reg.record_paid_buyer("feat-a", "alice");
        // Required rail is never gated by this registry.
        assert!(
            check_paid_buyer_mint_gate(&reg, EconomyScope::Required, "feat-a", "alice").is_ok()
        );
    }

    #[test]
    fn e7_meta_only_blocked_for_prior_buyer() {
        let mut reg = PaidBuyerRegistry::new();
        reg.record_paid_buyer("feat-a", "alice");
        let got = check_paid_buyer_mint_gate(&reg, EconomyScope::MetaOnly, "feat-a", "alice");
        assert_eq!(
            got,
            Err(PaidBuyerError::LaunderingBanned {
                feature_hash: "feat-a".into(),
                buyer: "alice".into(),
            })
        );
    }

    #[test]
    fn e7_meta_only_allowed_for_non_buyer() {
        let mut reg = PaidBuyerRegistry::new();
        reg.record_paid_buyer("feat-a", "alice");
        assert!(check_paid_buyer_mint_gate(&reg, EconomyScope::MetaOnly, "feat-a", "bob").is_ok());
        assert!(
            check_paid_buyer_mint_gate(&reg, EconomyScope::MetaOnly, "feat-b", "alice").is_ok()
        );
    }

    #[test]
    fn e7_clear_feature_lifts_all_bans() {
        let mut reg = PaidBuyerRegistry::new();
        reg.record_paid_buyer("feat-a", "alice");
        reg.record_paid_buyer("feat-a", "bob");
        reg.clear_feature("feat-a");
        assert!(!reg.is_banned("feat-a", "alice"));
        assert!(!reg.is_banned("feat-a", "bob"));
        assert_eq!(reg.banned_feature_count(), 0);
    }

    #[test]
    fn e7_serde_roundtrip_preserves_bans() {
        let mut reg = PaidBuyerRegistry::new();
        reg.record_paid_buyer("feat-a", "alice");
        reg.record_paid_buyer("feat-a", "bob");
        reg.record_paid_buyer("feat-b", "carol");
        let json = serde_json::to_string(&reg).unwrap();
        let back: PaidBuyerRegistry = serde_json::from_str(&json).unwrap();
        assert_eq!(back, reg);
        // Survives restart: all 3 bans intact.
        assert!(back.is_banned("feat-a", "alice"));
        assert!(back.is_banned("feat-a", "bob"));
        assert!(back.is_banned("feat-b", "carol"));
    }

    #[test]
    fn e7_legacy_record_without_registry_defaults_empty() {
        #[derive(Deserialize)]
        struct Legacy {
            #[serde(default)]
            reg: PaidBuyerRegistry,
        }
        let v: Legacy = serde_json::from_str("{}").unwrap();
        assert_eq!(v.reg.banned_feature_count(), 0);
    }
}
