//! D3 — Scope-aware gate for pool-share and funding operations.
//!
//! [`PoolShareRegistry`](crate::pool_shares::PoolShareRegistry) and
//! [`FundingRegistry`](crate::funding::FundingRegistry) accept raw UCR
//! inflows and outflows: they are both scope-agnostic. D3 bolts on a
//! pre-flight predicate that callers (mint/redeem/yield-draw paths) run
//! before invoking them, enforcing:
//!
//! - A **MetaOnly** claim never issues pool shares — never dilutes funders.
//! - A **MetaOnly** claim never draws floor yield from the pool.
//! - A **MetaOnly** entitlement never enters the redemption queue.
//!
//! The existing registries remain untouched. Each boundary (mint, redeem,
//! yield-advance) wires `check_*_scope` into its path.

use thiserror::Error;
use urace_types::EconomyScope;

/// Errors surfaced by the pool-funding scope gate.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PoolScopeError {
    /// MetaOnly claims cannot mint pool shares (would dilute funders).
    #[error("MetaOnly claim cannot mint pool shares")]
    MetaOnlyCannotDilute,
    /// MetaOnly claims cannot draw yield.
    #[error("MetaOnly claim cannot draw yield from pool")]
    MetaOnlyCannotDrawYield,
    /// MetaOnly entitlements cannot enter the redemption queue.
    #[error("MetaOnly entitlement cannot enter redemption queue")]
    MetaOnlyCannotRedeem,
    /// Amount must be strictly positive.
    #[error("amount must be > 0 (got {0})")]
    NonPositiveAmount(u64),
}

/// Check whether a share-issuance may proceed for a claim with `scope`.
pub fn check_share_issuance_scope(
    scope: EconomyScope,
    amount_units: u64,
) -> Result<(), PoolScopeError> {
    if amount_units == 0 {
        return Err(PoolScopeError::NonPositiveAmount(0));
    }
    match scope {
        EconomyScope::MetaOnly => Err(PoolScopeError::MetaOnlyCannotDilute),
        EconomyScope::Required => Ok(()),
    }
}

/// Check whether a floor-yield draw may proceed for a claim with `scope`.
pub fn check_yield_draw_scope(scope: EconomyScope) -> Result<(), PoolScopeError> {
    match scope {
        EconomyScope::MetaOnly => Err(PoolScopeError::MetaOnlyCannotDrawYield),
        EconomyScope::Required => Ok(()),
    }
}

/// Check whether a redemption-queue entry may be enqueued for an entitlement
/// with `scope`.
pub fn check_redemption_scope(
    scope: EconomyScope,
    amount_units: u64,
) -> Result<(), PoolScopeError> {
    if amount_units == 0 {
        return Err(PoolScopeError::NonPositiveAmount(0));
    }
    match scope {
        EconomyScope::MetaOnly => Err(PoolScopeError::MetaOnlyCannotRedeem),
        EconomyScope::Required => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d3_share_issuance_required_allowed() {
        assert!(check_share_issuance_scope(EconomyScope::Required, 100).is_ok());
    }

    #[test]
    fn d3_share_issuance_meta_only_denied() {
        assert_eq!(
            check_share_issuance_scope(EconomyScope::MetaOnly, 100),
            Err(PoolScopeError::MetaOnlyCannotDilute)
        );
    }

    #[test]
    fn d3_share_issuance_zero_amount_rejected() {
        assert_eq!(
            check_share_issuance_scope(EconomyScope::Required, 0),
            Err(PoolScopeError::NonPositiveAmount(0))
        );
    }

    #[test]
    fn d3_yield_draw_required_allowed() {
        assert!(check_yield_draw_scope(EconomyScope::Required).is_ok());
    }

    #[test]
    fn d3_yield_draw_meta_only_denied() {
        assert_eq!(
            check_yield_draw_scope(EconomyScope::MetaOnly),
            Err(PoolScopeError::MetaOnlyCannotDrawYield)
        );
    }

    #[test]
    fn d3_redemption_required_allowed() {
        assert!(check_redemption_scope(EconomyScope::Required, 250).is_ok());
    }

    #[test]
    fn d3_redemption_meta_only_denied() {
        assert_eq!(
            check_redemption_scope(EconomyScope::MetaOnly, 250),
            Err(PoolScopeError::MetaOnlyCannotRedeem)
        );
    }

    #[test]
    fn d3_redemption_zero_amount_rejected() {
        assert_eq!(
            check_redemption_scope(EconomyScope::Required, 0),
            Err(PoolScopeError::NonPositiveAmount(0))
        );
    }
}
