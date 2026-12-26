//! D9 — Full-system recursive cascade sweep.
//!
//! Every known UCR-bearing path must reject `EconomyScope::MetaOnly` at a
//! scope gate. This integration test imports every D1-D8 predicate and
//! asserts (a) `MetaOnly` is rejected on each and (b) `Required` is
//! accepted on each. New UCR paths are expected to add themselves here
//! as part of their own cascade PR.

use urace_config::TreasuryBreakerConfig;
use urace_economics::bootstrap_subsidy::{check_subsidy_scope, SubsidyError};
use urace_economics::mint_vesting::{check_vesting_scope, VestingError};
use urace_economics::pool_scope_gate::{
    check_redemption_scope, check_share_issuance_scope, check_yield_draw_scope, PoolScopeError,
};
use urace_economics::treasury_breaker::{EpochFlowSample, TreasuryBreaker};
use urace_governance::emergency_dispatch::freeze_affects_scope;
use urace_ledger::burn_on_redemption::{check_burn_scope, BurnError};
use urace_settlement::scope_gate::{check_scope_eligible, SettlementScopeError};
use urace_types::EconomyScope;
use urace_work::scope_escrow::{OpenDecision, ScopeEscrowGate};

/// D4 — bootstrap subsidy.
#[test]
fn d9_sweep_bootstrap_subsidy() {
    assert_eq!(
        check_subsidy_scope(EconomyScope::MetaOnly),
        Err(SubsidyError::MetaOnlyIneligible)
    );
    assert!(check_subsidy_scope(EconomyScope::Required).is_ok());
}

/// D5 — mint vesting.
#[test]
fn d9_sweep_mint_vesting() {
    assert_eq!(
        check_vesting_scope(EconomyScope::MetaOnly),
        Err(VestingError::MetaOnlyIneligible)
    );
    assert!(check_vesting_scope(EconomyScope::Required).is_ok());
}

/// D5 — burn on redemption.
#[test]
fn d9_sweep_burn_on_redemption() {
    assert_eq!(
        check_burn_scope(EconomyScope::MetaOnly),
        Err(BurnError::MetaOnlyIneligible)
    );
    assert!(check_burn_scope(EconomyScope::Required).is_ok());
}

/// D3 — pool share issuance.
#[test]
fn d9_sweep_pool_share_issuance() {
    assert_eq!(
        check_share_issuance_scope(EconomyScope::MetaOnly, 100),
        Err(PoolScopeError::MetaOnlyCannotDilute)
    );
    assert!(check_share_issuance_scope(EconomyScope::Required, 100).is_ok());
}

/// D3 — pool yield draw.
#[test]
fn d9_sweep_pool_yield_draw() {
    assert_eq!(
        check_yield_draw_scope(EconomyScope::MetaOnly),
        Err(PoolScopeError::MetaOnlyCannotDrawYield)
    );
    assert!(check_yield_draw_scope(EconomyScope::Required).is_ok());
}

/// D3 — pool redemption queue entry.
#[test]
fn d9_sweep_pool_redemption() {
    assert_eq!(
        check_redemption_scope(EconomyScope::MetaOnly, 250),
        Err(PoolScopeError::MetaOnlyCannotRedeem)
    );
    assert!(check_redemption_scope(EconomyScope::Required, 250).is_ok());
}

/// D2 — settlement rail eligibility.
#[test]
fn d9_sweep_settlement_rail() {
    assert_eq!(
        check_scope_eligible(EconomyScope::MetaOnly, 100),
        Err(SettlementScopeError::MetaOnlyIneligible)
    );
    assert!(check_scope_eligible(EconomyScope::Required, 100).is_ok());
}

/// D1 — escrow open (MetaOnly requester).
#[test]
fn d9_sweep_escrow_meta_requester() {
    let d = ScopeEscrowGate::check_open(EconomyScope::MetaOnly, EconomyScope::Required, 100)
        .expect("positive amount");
    assert!(matches!(d, OpenDecision::Deny(_)));
}

/// D1 — escrow open (MetaOnly asset).
#[test]
fn d9_sweep_escrow_meta_asset() {
    let d = ScopeEscrowGate::check_open(EconomyScope::Required, EconomyScope::MetaOnly, 100)
        .expect("positive amount");
    assert!(matches!(d, OpenDecision::Deny(_)));
}

/// D1 — escrow open (both Required).
#[test]
fn d9_sweep_escrow_required_allowed() {
    let d = ScopeEscrowGate::check_open(EconomyScope::Required, EconomyScope::Required, 100)
        .expect("positive amount");
    assert_eq!(d, OpenDecision::Allow);
}

/// D7 — emergency dispatch (FreezeMinting applies to UCR path only).
#[test]
fn d9_sweep_freeze_affects_scope() {
    assert!(!freeze_affects_scope(EconomyScope::MetaOnly));
    assert!(freeze_affects_scope(EconomyScope::Required));
}

/// D7 — treasury breaker ignores MetaOnly.
#[test]
fn d9_sweep_treasury_breaker_meta_only() {
    let mut b = TreasuryBreaker::new(TreasuryBreakerConfig::default());
    let sample = EpochFlowSample {
        epoch: 0,
        deposits_units: 0,
        borrow_fees_units: 0,
        settlement_fees_units: 0,
        redemptions_units: 1_000_000,
        subsidies_units: 0,
        payouts_units: 0,
    };
    // MetaOnly should be a no-op — no trip, no state change.
    let tripped = b.record_epoch_scoped(sample, 1.0, EconomyScope::MetaOnly);
    assert!(!tripped);
    assert!(!b.is_tripped());
}
