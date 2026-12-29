//! D2 — Scope-aware gate for settlement rail materialisation.
//!
//! No settlement instruction should ever be scheduled for a `MetaOnly`
//! entitlement: the free rail does not carry UCR consideration, so a
//! downstream rail (EVM, Lightning, Bank) must never pick it up.
//!
//! This module adds a pre-flight predicate + a scope-checked builder entry
//! point. The existing [`SettlementInstructionBuilder`](crate::instruction::SettlementInstructionBuilder)
//! API is intentionally unchanged — callers migrate to [`try_build_scoped`]
//! as the paid-rail boundary is wrapped crate-by-crate.

use thiserror::Error;
use urace_economics::{EconomicEntitlement, EntitlementFundingSource};
use urace_types::EconomyScope;

use crate::instruction::{SettlementInstruction, SettlementInstructionBuilder, SettlementRail};

/// Errors surfaced by the scope-aware settlement gate.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SettlementScopeError {
    /// Attempted to materialise a settlement for a `MetaOnly` claim.
    #[error("MetaOnly claim cannot materialise a settlement rail")]
    MetaOnlyIneligible,
    /// Entitlement amount must be strictly positive.
    #[error("settlement amount must be > 0 (got {0})")]
    NonPositiveAmount(u64),
}

/// Pre-flight predicate — returns `Err` when the pair would be rejected.
pub fn check_scope_eligible(
    scope: EconomyScope,
    amount_units: u64,
) -> Result<(), SettlementScopeError> {
    if amount_units == 0 {
        return Err(SettlementScopeError::NonPositiveAmount(0));
    }
    match scope {
        EconomyScope::MetaOnly => Err(SettlementScopeError::MetaOnlyIneligible),
        EconomyScope::Required => Ok(()),
    }
}

/// Build a [`SettlementInstruction`] after enforcing the scope gate.
///
/// Returns [`SettlementScopeError::MetaOnlyIneligible`] when `scope` is
/// `MetaOnly` — the underlying builder is never invoked.
pub fn try_build_scoped(
    entitlement: &EconomicEntitlement,
    funding: &EntitlementFundingSource,
    destination: &str,
    rail: SettlementRail,
    peg_rate_snapshot: u64,
    scope: EconomyScope,
) -> Result<SettlementInstruction, SettlementScopeError> {
    check_scope_eligible(scope, entitlement.amount_units)?;
    Ok(SettlementInstructionBuilder::build_with_peg(
        entitlement,
        funding,
        destination,
        rail,
        peg_rate_snapshot,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_economics::EntitlementReason;

    fn ent(id: &str, amount: u64) -> EconomicEntitlement {
        EconomicEntitlement {
            entitlement_id: id.to_owned(),
            account_id: "alice".to_owned(),
            amount_units: amount,
            reason: EntitlementReason::GovernanceReward,
            epoch: 1,
            authority_ref: "auth-ref".to_owned(),
            created_at_ms: 0,
            borrow_ref: None,
            borrow_price_ucr_at_creation: 0,
            peg_rate_at_creation: 0,
        }
    }

    fn fund() -> EntitlementFundingSource {
        EntitlementFundingSource::new("pool-1", "pool-acct", 10_000)
    }

    #[test]
    fn d2_required_scope_builds_successfully() {
        let e = ent("e-r", 500);
        let f = fund();
        let r = try_build_scoped(
            &e,
            &f,
            "0xdead",
            SettlementRail::Evm,
            1,
            EconomyScope::Required,
        );
        assert!(r.is_ok());
    }

    #[test]
    fn d2_meta_only_scope_blocks_build() {
        let e = ent("e-m", 500);
        let f = fund();
        let err = try_build_scoped(
            &e,
            &f,
            "0xdead",
            SettlementRail::Evm,
            1,
            EconomyScope::MetaOnly,
        )
        .unwrap_err();
        assert_eq!(err, SettlementScopeError::MetaOnlyIneligible);
    }

    #[test]
    fn d2_zero_amount_rejected_even_for_required() {
        let e = ent("e-0", 0);
        let f = fund();
        let err = try_build_scoped(
            &e,
            &f,
            "x",
            SettlementRail::Lightning,
            1,
            EconomyScope::Required,
        )
        .unwrap_err();
        assert_eq!(err, SettlementScopeError::NonPositiveAmount(0));
    }

    #[test]
    fn d2_check_scope_eligible_matches_builder() {
        assert!(check_scope_eligible(EconomyScope::Required, 100).is_ok());
        assert_eq!(
            check_scope_eligible(EconomyScope::MetaOnly, 100),
            Err(SettlementScopeError::MetaOnlyIneligible)
        );
        assert_eq!(
            check_scope_eligible(EconomyScope::Required, 0),
            Err(SettlementScopeError::NonPositiveAmount(0))
        );
    }

    #[test]
    fn d2_meta_only_rejected_on_all_rails() {
        let e = ent("e-rails", 1000);
        let f = fund();
        for rail in [
            SettlementRail::Evm,
            SettlementRail::Lightning,
            SettlementRail::Bank,
        ] {
            let err =
                try_build_scoped(&e, &f, "dest", rail, 1, EconomyScope::MetaOnly).unwrap_err();
            assert_eq!(err, SettlementScopeError::MetaOnlyIneligible);
        }
    }
}
