//! F4 — Bidirectional rep isolation.
//!
//! Rep earned on one rail must never apply to the other rail's pathways.
//! F3 pins **reads**; F4 pins **apply sites** — the moments where a rep
//! value feeds a decision (priority, pricing, boost multiplier, …).
//!
//! The rule is symmetric:
//!
//! - `rep_required` must not apply on any MetaOnly pathway.
//! - `rep_meta`     must not apply on any Required pathway.
//!
//! Any caller that holds a rep value and wants to use it as an input to
//! a pathway decision routes through [`verify_rep_isolation`] with the
//! pathway's scope and the rep's scope of origin. Mismatch returns
//! [`RepIsolationError::CrossRailApplication`].

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_types::EconomyScope;

/// A proposed rep application: `rep` from `rep_scope` is about to feed
/// a decision running inside `path_scope`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepApplication {
    pub path_scope: EconomyScope,
    pub rep_scope: EconomyScope,
    pub amount: f64,
}

#[derive(Debug, Error, PartialEq, Clone)]
pub enum RepIsolationError {
    #[error(
        "rep isolation violated: rep from {rep_scope:?} cannot apply on {path_scope:?} pathway"
    )]
    CrossRailApplication {
        path_scope: EconomyScope,
        rep_scope: EconomyScope,
    },
    #[error("negative rep amount refused: {amount}")]
    NegativeAmount { amount: f64 },
}

/// Allow only when the rep's origin rail matches the pathway rail.
pub fn verify_rep_isolation(app: &RepApplication) -> Result<(), RepIsolationError> {
    if app.amount < 0.0 {
        return Err(RepIsolationError::NegativeAmount { amount: app.amount });
    }
    if app.path_scope != app.rep_scope {
        return Err(RepIsolationError::CrossRailApplication {
            path_scope: app.path_scope,
            rep_scope: app.rep_scope,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(path: EconomyScope, rep: EconomyScope, amount: f64) -> RepApplication {
        RepApplication { path_scope: path, rep_scope: rep, amount }
    }

    #[test]
    fn f4_meta_rep_on_meta_path_allowed() {
        assert!(verify_rep_isolation(&app(
            EconomyScope::MetaOnly, EconomyScope::MetaOnly, 1.0
        )).is_ok());
    }

    #[test]
    fn f4_required_rep_on_required_path_allowed() {
        assert!(verify_rep_isolation(&app(
            EconomyScope::Required, EconomyScope::Required, 1.0
        )).is_ok());
    }

    #[test]
    fn f4_required_rep_blocked_on_meta_path() {
        assert!(matches!(
            verify_rep_isolation(&app(
                EconomyScope::MetaOnly, EconomyScope::Required, 1.0
            )),
            Err(RepIsolationError::CrossRailApplication {
                path_scope: EconomyScope::MetaOnly,
                rep_scope: EconomyScope::Required,
            })
        ));
    }

    #[test]
    fn f4_meta_rep_blocked_on_required_path() {
        assert!(matches!(
            verify_rep_isolation(&app(
                EconomyScope::Required, EconomyScope::MetaOnly, 1.0
            )),
            Err(RepIsolationError::CrossRailApplication {
                path_scope: EconomyScope::Required,
                rep_scope: EconomyScope::MetaOnly,
            })
        ));
    }

    #[test]
    fn f4_negative_amount_rejected() {
        assert!(matches!(
            verify_rep_isolation(&app(
                EconomyScope::MetaOnly, EconomyScope::MetaOnly, -0.1
            )),
            Err(RepIsolationError::NegativeAmount { .. })
        ));
    }

    #[test]
    fn f4_zero_amount_same_rail_allowed() {
        assert!(verify_rep_isolation(&app(
            EconomyScope::Required, EconomyScope::Required, 0.0
        )).is_ok());
    }
}
