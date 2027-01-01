//! E11 — Skip-paid-mint dedup.
//!
//! When a feature with `feature_hash` already carries a `MetaOnly` mint on
//! the free rail, a subsequent `Required` mint of *the exact same hash* is
//! economically redundant — the identical artifact already exists free,
//! so forcing a paid duplicate buys nothing. This module short-circuits
//! that specific case to [`DedupDecision::SkipRedundant`].
//!
//! Scope deliberately narrow:
//! - Same `feature_hash`, requested `Required`, existing `MetaOnly` → skip.
//! - Everything else (`MetaOnly` request after `Required` existing, same-scope
//!   dup, no existing mint) → `Allow`. The paid-buyer laundering ban (E5/E7)
//!   handles the inverse case where a buyer who paid tries to re-mint free.
//!
//! Pure policy: the module answers, the caller chooses whether to emit the
//! mint record or reuse the existing one.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use urace_types::EconomyScope;

use crate::paid_buyer_registry::FeatureHash;

/// Smallest registry needed for the decision. In practice the caller
/// projects its wider mint ledger down into this shape.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeatureMintRegistry {
    /// `feature_hash → the first (canonical) scope minted`.
    first_mint: BTreeMap<FeatureHash, EconomyScope>,
}

impl FeatureMintRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record the canonical mint scope for `feature_hash`. First writer wins;
    /// subsequent calls are no-ops so a late `Required` write cannot clobber
    /// the earlier `MetaOnly` entry that drives the short-circuit.
    pub fn record_first_mint(&mut self, feature_hash: impl Into<FeatureHash>, scope: EconomyScope) {
        self.first_mint.entry(feature_hash.into()).or_insert(scope);
    }

    pub fn first_mint_scope(&self, feature_hash: &str) -> Option<EconomyScope> {
        self.first_mint.get(feature_hash).copied()
    }

    pub fn len(&self) -> usize {
        self.first_mint.len()
    }

    pub fn is_empty(&self) -> bool {
        self.first_mint.is_empty()
    }
}

/// Outcome of the mint-dedup check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DedupDecision {
    /// No short-circuit applies; proceed with the mint.
    Allow,
    /// A `MetaOnly` mint of the same feature already exists; the
    /// requested `Required` mint is redundant. Caller should treat the
    /// request as a no-op and surface the existing MetaOnly mint.
    SkipRedundant { existing_scope: EconomyScope },
}

/// Decide whether `requested_scope` mint of `feature_hash` should be skipped
/// as redundant. See module docs for the full matrix.
pub fn check_mint_dedup(
    registry: &FeatureMintRegistry,
    feature_hash: &str,
    requested_scope: EconomyScope,
) -> DedupDecision {
    match (registry.first_mint_scope(feature_hash), requested_scope) {
        (Some(EconomyScope::MetaOnly), EconomyScope::Required) => DedupDecision::SkipRedundant {
            existing_scope: EconomyScope::MetaOnly,
        },
        _ => DedupDecision::Allow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e11_no_existing_mint_allows_either_scope() {
        let reg = FeatureMintRegistry::new();
        assert_eq!(
            check_mint_dedup(&reg, "h", EconomyScope::MetaOnly),
            DedupDecision::Allow
        );
        assert_eq!(
            check_mint_dedup(&reg, "h", EconomyScope::Required),
            DedupDecision::Allow
        );
    }

    #[test]
    fn e11_required_after_metaonly_short_circuits() {
        let mut reg = FeatureMintRegistry::new();
        reg.record_first_mint("h", EconomyScope::MetaOnly);
        assert_eq!(
            check_mint_dedup(&reg, "h", EconomyScope::Required),
            DedupDecision::SkipRedundant {
                existing_scope: EconomyScope::MetaOnly
            },
        );
    }

    #[test]
    fn e11_metaonly_after_required_still_allowed() {
        // Inverse case is handled by the paid-buyer laundering ban (E5/E7),
        // not by this short-circuit. MetaOnly after Required stays Allow.
        let mut reg = FeatureMintRegistry::new();
        reg.record_first_mint("h", EconomyScope::Required);
        assert_eq!(
            check_mint_dedup(&reg, "h", EconomyScope::MetaOnly),
            DedupDecision::Allow
        );
    }

    #[test]
    fn e11_same_scope_repeat_is_allowed() {
        // Duplicate-of-same-scope is not this module's job — the mint ledger
        // decides whether a second record is appended or deduped.
        let mut reg = FeatureMintRegistry::new();
        reg.record_first_mint("h", EconomyScope::MetaOnly);
        assert_eq!(
            check_mint_dedup(&reg, "h", EconomyScope::MetaOnly),
            DedupDecision::Allow
        );
        reg.record_first_mint("h2", EconomyScope::Required);
        assert_eq!(
            check_mint_dedup(&reg, "h2", EconomyScope::Required),
            DedupDecision::Allow
        );
    }

    #[test]
    fn e11_first_mint_scope_wins() {
        // Idempotency: a late Required write must not replace the earlier
        // MetaOnly scope, or the short-circuit would silently vanish.
        let mut reg = FeatureMintRegistry::new();
        reg.record_first_mint("h", EconomyScope::MetaOnly);
        reg.record_first_mint("h", EconomyScope::Required);
        assert_eq!(reg.first_mint_scope("h"), Some(EconomyScope::MetaOnly));
        assert!(matches!(
            check_mint_dedup(&reg, "h", EconomyScope::Required),
            DedupDecision::SkipRedundant { .. }
        ));
    }

    #[test]
    fn e11_distinct_features_are_independent() {
        let mut reg = FeatureMintRegistry::new();
        reg.record_first_mint("h1", EconomyScope::MetaOnly);
        assert_eq!(
            check_mint_dedup(&reg, "h1", EconomyScope::Required),
            DedupDecision::SkipRedundant {
                existing_scope: EconomyScope::MetaOnly
            },
        );
        assert_eq!(
            check_mint_dedup(&reg, "h2", EconomyScope::Required),
            DedupDecision::Allow
        );
    }

    #[test]
    fn e11_registry_serde_roundtrip() {
        let mut reg = FeatureMintRegistry::new();
        reg.record_first_mint("h1", EconomyScope::MetaOnly);
        reg.record_first_mint("h2", EconomyScope::Required);
        let json = serde_json::to_string(&reg).unwrap();
        let back: FeatureMintRegistry = serde_json::from_str(&json).unwrap();
        assert_eq!(back, reg);
    }
}
