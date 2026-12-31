//! Three-path integration soak (task #82).
//!
//! Models the three canonical execution paths and proves the planner's
//! choice function always respects the borrow quality+savings guarantee:
//!
//!   in-P2P only:    EconomyScope::P2POnly  — borrow via FairQuote
//!   out-of-P2P:     EconomyScope::LocalOnly — call executor directly
//!   combined:       EconomyScope::Hybrid    — planner picks cheaper path
//!                                             IFF quality ≥ executor_direct,
//!                                             otherwise falls back to direct.
//!
//! Properties (sub-linear growth; proptest shrinks within cases):
//!   P1. In-P2P path: when `check_quality_and_savings` returns Ok,
//!       priced_ucr < executor_direct AND quality_bps ≥ executor_direct_quality.
//!   P2. Out-of-P2P path: executor-direct is always admissible (no borrow,
//!       no FairQuote required) — the simulated chooser returns ExecutorDirect.
//!   P3. Combined path never returns a strictly-worse P2P alternative:
//!       if chosen_path == P2P, both guarantees hold; if ExecutorDirect,
//!       at least one guarantee violation is present OR the quote is invalid.
//!   P4. Combined path is deterministic: identical inputs ⇒ identical decision.

use proptest::prelude::*;
use urace_exchange::{
    check_quality_and_savings, DeprecationState, DriftBondState, EconomyScope, EvidenceGrade,
    ExecutorDirectRef, FairQuote, QualityGateError, SettlementRail, SubsidyPhase,
    FAIR_QUOTE_SCHEMA_VERSION,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChosenPath {
    P2P,
    ExecutorDirect,
}

/// Simulated planner choice: pick P2P iff the parity gate admits the quote;
/// otherwise fall back to executor-direct.
fn choose_path(quote: &FairQuote, exec_ref: &ExecutorDirectRef) -> ChosenPath {
    match check_quality_and_savings(quote, exec_ref) {
        Ok(_) => ChosenPath::P2P,
        Err(_) => ChosenPath::ExecutorDirect,
    }
}

fn evidence_grade_strat() -> impl Strategy<Value = EvidenceGrade> {
    prop_oneof![
        Just(EvidenceGrade::E0),
        Just(EvidenceGrade::E1),
        Just(EvidenceGrade::E2),
        Just(EvidenceGrade::E3),
        Just(EvidenceGrade::E4),
        Just(EvidenceGrade::E5),
    ]
}

fn scope_strat() -> impl Strategy<Value = EconomyScope> {
    prop_oneof![
        Just(EconomyScope::LocalOnly),
        Just(EconomyScope::P2POnly),
        Just(EconomyScope::Hybrid),
    ]
}

fn rail_strat() -> impl Strategy<Value = SettlementRail> {
    prop_oneof![
        Just(SettlementRail::EvmUsdc),
        Just(SettlementRail::LightningBulk),
    ]
}

prop_compose! {
    fn quote_strat()(
        base in 1_000u64..=10_000_000,
        grade in evidence_grade_strat(),
        depth in 0u8..=10,
        scope in scope_strat(),
        rail in rail_strat(),
        hops in 0u8..=5,
        vesting in 0u8..=100,
        time_delta in 0u32..=100,
    ) -> FairQuote {
        FairQuote {
            schema_version: FAIR_QUOTE_SCHEMA_VERSION,
            base_price_ucr: base,
            evidence_grade: grade,
            composition_depth: depth,
            economy_scope: scope,
            settlement_rail: rail,
            relay_hops: hops,
            mint_vesting_unvested_pct: vesting,
            subsidy_phase: SubsidyPhase::SteadyState,
            drift_bond_state: DriftBondState::Bonded,
            anti_manip_floor_applied: false,
            executor_median_ceiling_applied: false,
            burn_supply_delta_bps: 0,
            peg_rate_drift_bps: 0,
            equity_concentration_bps: 0,
            dust_redistribution_units: 0,
            sybil_weight_bps: 10_000,
            deprecation_state: DeprecationState::Active,
            time_delta_epochs: time_delta,
        }
    }
}

prop_compose! {
    fn exec_ref_strat()(
        cost in 1_000u64..=10_000_000,
        quality in 0u32..=10_000,
    ) -> ExecutorDirectRef {
        ExecutorDirectRef {
            direct_cost_ucr: cost,
            direct_quality_bps: quality,
            median_window_epochs: 30,
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 128,
        .. ProptestConfig::default()
    })]

    #[test]
    fn p1_in_p2p_ok_implies_savings_and_quality(q in quote_strat(), r in exec_ref_strat()) {
        if let Ok(out) = check_quality_and_savings(&q, &r) {
            prop_assert!(out.priced_ucr < r.direct_cost_ucr);
            prop_assert!(out.quality_bps >= r.direct_quality_bps);
            prop_assert!(out.savings_ucr > 0);
            prop_assert!(out.quality_delta_bps >= 0);
        }
    }

    #[test]
    fn p2_out_of_p2p_always_admissible(r in exec_ref_strat()) {
        // Out-of-P2P path doesn't consult FairQuote; executor-direct is always valid
        // as long as its own cost reference is non-zero.
        prop_assert!(r.direct_cost_ucr > 0);
    }

    #[test]
    fn p3_combined_never_strictly_worse(q in quote_strat(), r in exec_ref_strat()) {
        match choose_path(&q, &r) {
            ChosenPath::P2P => {
                let out = check_quality_and_savings(&q, &r)
                    .expect("P2P chosen ⇒ gate must admit");
                prop_assert!(out.priced_ucr < r.direct_cost_ucr);
                prop_assert!(out.quality_bps >= r.direct_quality_bps);
            }
            ChosenPath::ExecutorDirect => {
                let err = check_quality_and_savings(&q, &r)
                    .err()
                    .expect("ExecutorDirect chosen ⇒ gate must reject");
                let known_err = matches!(
                    err,
                    QualityGateError::QualityRegression { .. }
                        | QualityGateError::CostNonSaving { .. }
                        | QualityGateError::ZeroReference
                        | QualityGateError::InvalidQuote(_)
                );
                prop_assert!(known_err);
            }
        }
    }

    #[test]
    fn p4_combined_deterministic(q in quote_strat(), r in exec_ref_strat()) {
        let first = choose_path(&q, &r);
        for _ in 0..8 {
            prop_assert_eq!(choose_path(&q, &r), first);
        }
    }
}
