//! Scope-preference selector (A6).
//!
//! Default policy: `MetaOnly ≻ Required` at equal `(rep, quality)` — free-rail
//! wins the tie. If the top MetaOnly candidate falls below `quality_floor_meta`
//! (default 0.6), the selector falls through to Required.
//!
//! Override via `SelectionPreference::PaidFirst` or `::WarrantyRequired`
//! (same effect: force Required-first).

use serde::{Deserialize, Serialize};
use urace_types::EconomyScope;

/// Default MetaOnly quality floor — below this, fall through to Required.
pub const DEFAULT_QUALITY_FLOOR_META: f64 = 0.6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SelectionPreference {
    /// Default: free-rail first, fall through on low quality.
    #[default]
    MetaOnlyFirst,
    /// Force Required-first.
    PaidFirst,
    /// Alias for `PaidFirst` — caller wants warranty-backed delivery.
    WarrantyRequired,
}

#[derive(Debug, Clone)]
pub struct SelectionCandidate {
    pub feature_id: String,
    pub scope: EconomyScope,
    /// Normalized reputation score, higher = better.
    pub rep: f64,
    /// Quality score in [0.0, 1.0].
    pub quality: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SelectionError {
    #[error("no candidates")]
    NoCandidates,
    #[error("no candidate meets selection criteria")]
    NoMatch,
}

/// Select the preferred candidate.
///
/// Rules:
/// 1. Partition candidates by scope.
/// 2. In each partition, rank by `(rep + quality)` desc.
/// 3. Apply preference:
///    - `MetaOnlyFirst`: take top MetaOnly if `quality >= floor`; else top Required.
///    - `PaidFirst` / `WarrantyRequired`: take top Required; else top MetaOnly.
pub fn select_preferred(
    candidates: &[SelectionCandidate],
    preference: SelectionPreference,
    quality_floor_meta: f64,
) -> Result<SelectionCandidate, SelectionError> {
    if candidates.is_empty() {
        return Err(SelectionError::NoCandidates);
    }

    let top_meta = candidates
        .iter()
        .filter(|c| c.scope == EconomyScope::MetaOnly)
        .max_by(|a, b| {
            (a.rep + a.quality)
                .partial_cmp(&(b.rep + b.quality))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    let top_required = candidates
        .iter()
        .filter(|c| c.scope == EconomyScope::Required)
        .max_by(|a, b| {
            (a.rep + a.quality)
                .partial_cmp(&(b.rep + b.quality))
                .unwrap_or(std::cmp::Ordering::Equal)
        });

    match preference {
        SelectionPreference::MetaOnlyFirst => {
            if let Some(m) = top_meta {
                if m.quality >= quality_floor_meta {
                    return Ok(m.clone());
                }
            }
            top_required
                .or(top_meta)
                .cloned()
                .ok_or(SelectionError::NoMatch)
        }
        SelectionPreference::PaidFirst | SelectionPreference::WarrantyRequired => top_required
            .or(top_meta)
            .cloned()
            .ok_or(SelectionError::NoMatch),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(id: &str, scope: EconomyScope, rep: f64, quality: f64) -> SelectionCandidate {
        SelectionCandidate {
            feature_id: id.into(),
            scope,
            rep,
            quality,
        }
    }

    #[test]
    fn a6_meta_only_wins_tie_by_default() {
        let cs = vec![
            cand("r", EconomyScope::Required, 0.5, 0.8),
            cand("m", EconomyScope::MetaOnly, 0.5, 0.8),
        ];
        let picked = select_preferred(
            &cs,
            SelectionPreference::MetaOnlyFirst,
            DEFAULT_QUALITY_FLOOR_META,
        )
        .unwrap();
        assert_eq!(picked.feature_id, "m");
    }

    #[test]
    fn a6_meta_below_floor_falls_through_to_required() {
        let cs = vec![
            cand("r", EconomyScope::Required, 0.1, 0.65),
            cand("m", EconomyScope::MetaOnly, 0.9, 0.5), // below 0.6 floor
        ];
        let picked = select_preferred(
            &cs,
            SelectionPreference::MetaOnlyFirst,
            DEFAULT_QUALITY_FLOOR_META,
        )
        .unwrap();
        assert_eq!(picked.feature_id, "r");
    }

    #[test]
    fn a6_paid_first_override_picks_required() {
        let cs = vec![
            cand("r", EconomyScope::Required, 0.1, 0.65),
            cand("m", EconomyScope::MetaOnly, 0.9, 0.95),
        ];
        let picked = select_preferred(
            &cs,
            SelectionPreference::PaidFirst,
            DEFAULT_QUALITY_FLOOR_META,
        )
        .unwrap();
        assert_eq!(picked.feature_id, "r");
    }

    #[test]
    fn a6_warranty_required_is_paid_first_alias() {
        let cs = vec![
            cand("r", EconomyScope::Required, 0.1, 0.6),
            cand("m", EconomyScope::MetaOnly, 0.9, 0.9),
        ];
        let picked = select_preferred(
            &cs,
            SelectionPreference::WarrantyRequired,
            DEFAULT_QUALITY_FLOOR_META,
        )
        .unwrap();
        assert_eq!(picked.feature_id, "r");
    }

    #[test]
    fn a6_no_candidates_errors() {
        let err = select_preferred(
            &[],
            SelectionPreference::MetaOnlyFirst,
            DEFAULT_QUALITY_FLOOR_META,
        )
        .unwrap_err();
        assert_eq!(err, SelectionError::NoCandidates);
    }

    #[test]
    fn a6_paid_first_with_only_meta_falls_back_to_meta() {
        let cs = vec![cand("m", EconomyScope::MetaOnly, 0.9, 0.9)];
        let picked = select_preferred(
            &cs,
            SelectionPreference::PaidFirst,
            DEFAULT_QUALITY_FLOOR_META,
        )
        .unwrap();
        assert_eq!(picked.feature_id, "m");
    }

    #[test]
    fn a6_higher_rep_plus_quality_wins_within_scope() {
        let cs = vec![
            cand("m-lo", EconomyScope::MetaOnly, 0.2, 0.7),
            cand("m-hi", EconomyScope::MetaOnly, 0.5, 0.9),
        ];
        let picked = select_preferred(
            &cs,
            SelectionPreference::MetaOnlyFirst,
            DEFAULT_QUALITY_FLOOR_META,
        )
        .unwrap();
        assert_eq!(picked.feature_id, "m-hi");
    }
}
