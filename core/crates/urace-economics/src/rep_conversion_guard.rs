//! F2 — Rep non-transferability + no-convert invariant.
//!
//! Reputation is non-fungible and non-transferable:
//!
//! 1. No path converts `rep_meta` into `rep_required` or vice versa — the two
//!    rails stay structurally isolated (F1 lays the storage; F2 forbids the
//!    conversion operation).
//! 2. Rep never transfers between users. Rep is earned by an action; it is
//!    not a liquid asset.
//!
//! This module is the compile-time anchor for both rules. Any code that would
//! debit one scope and credit another, or move rep between users, must route
//! through [`verify_no_rep_transfer`] which refuses every non-identity move.
//!
//! Pure policy: it answers, it does not write.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_types::EconomyScope;

/// Attempted rep movement, as proposed by a caller.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepTransferAttempt {
    pub source_user: String,
    pub dest_user: String,
    pub source_scope: EconomyScope,
    pub dest_scope: EconomyScope,
    pub amount: f64,
}

#[derive(Debug, Error, PartialEq, Clone)]
pub enum RepTransferError {
    #[error(
        "rep non-transferability violated: {source_user} → {dest_user} (rep stays with earner)"
    )]
    CrossUser {
        source_user: String,
        dest_user: String,
    },
    #[error(
        "rep no-convert violated: {from:?} → {to:?} (rep_meta and rep_required never interconvert)"
    )]
    CrossScope {
        from: EconomyScope,
        to: EconomyScope,
    },
    #[error("negative rep amount refused: {amount}")]
    NegativeAmount { amount: f64 },
}

/// Verify that `attempt` is a no-op (same user, same scope). Any other shape
/// is a rule violation and is rejected.
pub fn verify_no_rep_transfer(attempt: &RepTransferAttempt) -> Result<(), RepTransferError> {
    if attempt.amount < 0.0 {
        return Err(RepTransferError::NegativeAmount {
            amount: attempt.amount,
        });
    }
    if attempt.source_user != attempt.dest_user {
        return Err(RepTransferError::CrossUser {
            source_user: attempt.source_user.clone(),
            dest_user: attempt.dest_user.clone(),
        });
    }
    if attempt.source_scope != attempt.dest_scope {
        return Err(RepTransferError::CrossScope {
            from: attempt.source_scope,
            to: attempt.dest_scope,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(scope: EconomyScope, user: &str) -> RepTransferAttempt {
        RepTransferAttempt {
            source_user: user.to_owned(),
            dest_user: user.to_owned(),
            source_scope: scope,
            dest_scope: scope,
            amount: 1.0,
        }
    }

    #[test]
    fn f2_identity_move_passes() {
        assert!(verify_no_rep_transfer(&same(EconomyScope::MetaOnly, "alice")).is_ok());
        assert!(verify_no_rep_transfer(&same(EconomyScope::Required, "alice")).is_ok());
    }

    #[test]
    fn f2_cross_user_rejected() {
        let mut a = same(EconomyScope::MetaOnly, "alice");
        a.dest_user = "bob".into();
        assert!(matches!(
            verify_no_rep_transfer(&a),
            Err(RepTransferError::CrossUser { .. })
        ));
    }

    #[test]
    fn f2_meta_to_required_rejected() {
        let mut a = same(EconomyScope::MetaOnly, "alice");
        a.dest_scope = EconomyScope::Required;
        assert!(matches!(
            verify_no_rep_transfer(&a),
            Err(RepTransferError::CrossScope {
                from: EconomyScope::MetaOnly,
                to: EconomyScope::Required
            })
        ));
    }

    #[test]
    fn f2_required_to_meta_rejected() {
        let mut a = same(EconomyScope::Required, "alice");
        a.dest_scope = EconomyScope::MetaOnly;
        assert!(matches!(
            verify_no_rep_transfer(&a),
            Err(RepTransferError::CrossScope {
                from: EconomyScope::Required,
                to: EconomyScope::MetaOnly
            })
        ));
    }

    #[test]
    fn f2_cross_user_wins_over_cross_scope_reporting() {
        // Both rules violated at once — stable error ordering: CrossUser first.
        let a = RepTransferAttempt {
            source_user: "alice".into(),
            dest_user: "bob".into(),
            source_scope: EconomyScope::MetaOnly,
            dest_scope: EconomyScope::Required,
            amount: 1.0,
        };
        assert!(matches!(
            verify_no_rep_transfer(&a),
            Err(RepTransferError::CrossUser { .. })
        ));
    }

    #[test]
    fn f2_negative_amount_rejected() {
        let mut a = same(EconomyScope::Required, "alice");
        a.amount = -0.5;
        assert!(matches!(
            verify_no_rep_transfer(&a),
            Err(RepTransferError::NegativeAmount { .. })
        ));
    }

    #[test]
    fn f2_zero_amount_still_identity_ok() {
        let mut a = same(EconomyScope::MetaOnly, "alice");
        a.amount = 0.0;
        assert!(verify_no_rep_transfer(&a).is_ok());
    }
}
