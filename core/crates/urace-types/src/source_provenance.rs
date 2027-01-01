//! Source-provenance tag for feature artifacts (E1).
//!
//! Tracks where an artifact entered the system so downstream engines
//! (mint-gate, selector, compose-on-top) can refuse laundering. Taint
//! is transitive: derived artifacts inherit the strongest input taint.

use serde::{Deserialize, Serialize};

/// Where a feature artifact originated. Ordering reflects taint strength:
/// `BorrowedRequired` is strongest (never relaxes), `MintedFree` is weakest.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "snake_case")]
pub enum SourceProvenance {
    /// Own clean mint on the MetaOnly rail — no settlement obligation inherited.
    #[default]
    MintedFree,
    /// Own paid mint on the Required rail — settlement already honored.
    MintedPaid,
    /// Rebuilt locally by the operator's own executor from a tainted input.
    RebuiltExecutor,
    /// Rebuilt via escrowed work from a tainted input.
    RebuiltEscrow,
    /// Borrowed from the Required rail — strongest taint; never relaxes.
    BorrowedRequired,
}

impl SourceProvenance {
    /// Transitive-taint combinator. The strongest input wins.
    #[must_use]
    pub fn taint_max(self, other: Self) -> Self {
        core::cmp::max(self, other)
    }

    /// Fold over a set of input provenances to produce the derived artifact's tag.
    /// Empty iterator yields `MintedFree` (the weakest, i.e. no inherited taint).
    pub fn taint_all<I: IntoIterator<Item = Self>>(inputs: I) -> Self {
        inputs.into_iter().fold(Self::MintedFree, Self::taint_max)
    }

    /// Stable short tag for logs and ledger records.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::MintedFree => "minted_free",
            Self::MintedPaid => "minted_paid",
            Self::RebuiltExecutor => "rebuilt_executor",
            Self::RebuiltEscrow => "rebuilt_escrow",
            Self::BorrowedRequired => "borrowed_required",
        }
    }

    /// True when this provenance carries a Required-rail settlement obligation
    /// that any derived artifact must honor.
    #[must_use]
    pub const fn is_tainted_required(self) -> bool {
        matches!(self, Self::BorrowedRequired)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_minted_free() {
        assert_eq!(SourceProvenance::default(), SourceProvenance::MintedFree);
    }

    #[test]
    fn taint_ordering_borrowed_required_dominates() {
        use SourceProvenance::*;
        assert!(MintedFree < MintedPaid);
        assert!(MintedPaid < RebuiltExecutor);
        assert!(RebuiltExecutor < RebuiltEscrow);
        assert!(RebuiltEscrow < BorrowedRequired);
    }

    #[test]
    fn taint_max_picks_strongest() {
        use SourceProvenance::*;
        assert_eq!(MintedFree.taint_max(BorrowedRequired), BorrowedRequired);
        assert_eq!(BorrowedRequired.taint_max(MintedFree), BorrowedRequired);
        assert_eq!(RebuiltExecutor.taint_max(MintedPaid), RebuiltExecutor);
    }

    #[test]
    fn taint_all_empty_is_free() {
        assert_eq!(
            SourceProvenance::taint_all(std::iter::empty()),
            SourceProvenance::MintedFree
        );
    }

    #[test]
    fn taint_all_folds_strongest() {
        use SourceProvenance::*;
        let got = SourceProvenance::taint_all([MintedFree, RebuiltExecutor, BorrowedRequired]);
        assert_eq!(got, BorrowedRequired);
    }

    #[test]
    fn serde_roundtrip_snake_case() {
        let s = serde_json::to_string(&SourceProvenance::BorrowedRequired).unwrap();
        assert_eq!(s, "\"borrowed_required\"");
        let back: SourceProvenance = serde_json::from_str("\"minted_free\"").unwrap();
        assert_eq!(back, SourceProvenance::MintedFree);
    }

    #[test]
    fn legacy_record_without_field_defaults_to_minted_free() {
        #[derive(Deserialize)]
        struct Legacy {
            #[serde(default)]
            prov: SourceProvenance,
        }
        let v: Legacy = serde_json::from_str("{}").unwrap();
        assert_eq!(v.prov, SourceProvenance::MintedFree);
    }

    #[test]
    fn tag_stable() {
        assert_eq!(SourceProvenance::MintedFree.tag(), "minted_free");
        assert_eq!(
            SourceProvenance::BorrowedRequired.tag(),
            "borrowed_required"
        );
    }

    #[test]
    fn is_tainted_required_only_for_borrowed() {
        use SourceProvenance::*;
        assert!(BorrowedRequired.is_tainted_required());
        for p in [MintedFree, MintedPaid, RebuiltExecutor, RebuiltEscrow] {
            assert!(!p.is_tainted_required());
        }
    }
}
