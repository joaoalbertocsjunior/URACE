//! Proptest coverage for `FairQuote` + `borrow_quality_gate`.
//!
//! Properties under test (all sub-linear growth; proptest shrinks within cases):
//! 1. Priced quote is bounded: base/2 ≤ priced ≤ base*2 (clamped band).
//! 2. Priced quote is deterministic: same inputs ⇒ same output.
//! 3. Quality score is monotone non-decreasing in evidence grade.
//! 4. Priced quote serializes → deserializes without drift (replay invariant).
//! 5. Parity gate: when quality ≥ reference AND priced < reference cost,
//!    `check_quality_and_savings` returns Ok; otherwise it returns the specific err.
//! 6. No panics on random valid inputs.

use proptest::prelude::*;

use urace_exchange::{
    check_quality_and_savings, DeprecationState, DriftBondState, EconomyScope, EvidenceGrade,
    ExecutorDirectRef, FairQuote, QualityGateError, SettlementRail, SubsidyPhase, BPS_SCALE,
    FAIR_QUOTE_SCHEMA_VERSION,
};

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

fn economy_scope_strat() -> impl Strategy<Value = EconomyScope> {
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

fn subsidy_strat() -> impl Strategy<Value = SubsidyPhase> {
    prop_oneof![
        Just(SubsidyPhase::PreBootstrap),
        Just(SubsidyPhase::PhaseIn),
        Just(SubsidyPhase::SteadyState),
        Just(SubsidyPhase::PhaseOut),
        Just(SubsidyPhase::Expired),
    ]
}

fn drift_strat() -> impl Strategy<Value = DriftBondState> {
    prop_oneof![
        Just(DriftBondState::Unbonded),
        Just(DriftBondState::Bonded),
        Just(DriftBondState::Slashed),
        Just(DriftBondState::Released),
    ]
}

fn deprec_non_force_strat() -> impl Strategy<Value = DeprecationState> {
    prop_oneof![
        Just(DeprecationState::Active),
        Just(DeprecationState::Soft),
    ]
}

fn fair_quote_strat() -> impl Strategy<Value = FairQuote> {
    (
        (
            1_000u64..=10_000_000u64,
            evidence_grade_strat(),
            0u8..=10,
            economy_scope_strat(),
            rail_strat(),
        ),
        (
            0u8..=10,
            0u8..=100,
            subsidy_strat(),
            drift_strat(),
            any::<bool>(),
            any::<bool>(),
        ),
        (
            -5_000i32..=5_000i32,
            -5_000i32..=5_000i32,
            0u16..=10_000u16,
            0u64..=10_000u64,
            0u16..=10_000u16,
        ),
        (deprec_non_force_strat(), 0u32..=100u32),
    )
        .prop_map(
            |(
                (base, grade, depth, scope, rail),
                (hops, vest_pct, subsidy, drift, floor, ceiling),
                (burn, peg, equity, dust, sybil),
                (deprec, time),
            )| FairQuote {
                schema_version: FAIR_QUOTE_SCHEMA_VERSION,
                base_price_ucr: base,
                evidence_grade: grade,
                composition_depth: depth,
                economy_scope: scope,
                settlement_rail: rail,
                relay_hops: hops,
                mint_vesting_unvested_pct: vest_pct,
                subsidy_phase: subsidy,
                drift_bond_state: drift,
                anti_manip_floor_applied: floor,
                executor_median_ceiling_applied: ceiling,
                burn_supply_delta_bps: burn,
                peg_rate_drift_bps: peg,
                equity_concentration_bps: equity,
                dust_redistribution_units: dust,
                sybil_weight_bps: sybil,
                deprecation_state: deprec,
                time_delta_epochs: time,
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        .. ProptestConfig::default()
    })]

    #[test]
    fn priced_quote_is_within_half_to_double_band(q in fair_quote_strat()) {
        q.validate().expect("valid quote");
        let priced = q.priced_ucr();
        let lower = q.base_price_ucr / 2;
        let upper = q.base_price_ucr.saturating_mul(2);
        prop_assert!(priced >= lower, "priced {} < lower {}", priced, lower);
        prop_assert!(priced <= upper, "priced {} > upper {}", priced, upper);
    }

    #[test]
    fn priced_quote_is_deterministic(q in fair_quote_strat()) {
        let a = q.priced_ucr();
        let b = q.priced_ucr();
        let c = q.clone().priced_ucr();
        prop_assert_eq!(a, b);
        prop_assert_eq!(a, c);
    }

    #[test]
    fn quality_monotone_in_evidence_grade(mut q in fair_quote_strat()) {
        q.evidence_grade = EvidenceGrade::E0;
        q.validate().unwrap();
        let q0 = q.quality_score_bps();
        q.evidence_grade = EvidenceGrade::E5;
        q.validate().unwrap();
        let q5 = q.quality_score_bps();
        prop_assert!(q5 >= q0, "E5 quality {} < E0 {}", q5, q0);
    }

    #[test]
    fn serialize_roundtrip_preserves_priced_quote(q in fair_quote_strat()) {
        let bytes = serde_json::to_vec(&q).unwrap();
        let back: FairQuote = serde_json::from_slice(&bytes).unwrap();
        prop_assert_eq!(q.priced_ucr(), back.priced_ucr());
        prop_assert_eq!(q.quality_score_bps(), back.quality_score_bps());
    }

    #[test]
    fn total_delta_is_within_global_clamp(q in fair_quote_strat()) {
        let total = q.total_delta_bps();
        prop_assert!(total >= -5_000);
        prop_assert!(total <= 10_000);
    }

    #[test]
    fn quality_score_is_bounded_bps(q in fair_quote_strat()) {
        let s = q.quality_score_bps();
        prop_assert!(s <= BPS_SCALE as u32);
    }

    #[test]
    fn parity_gate_rejects_quality_regression(
        q in fair_quote_strat(),
        exec_q in 0u32..=BPS_SCALE as u32,
    ) {
        let exec_cost = u64::MAX / 2; // trivially savings-side OK
        let r = ExecutorDirectRef {
            direct_cost_ucr: exec_cost,
            direct_quality_bps: exec_q,
            median_window_epochs: 30,
        };
        match check_quality_and_savings(&q, &r) {
            Ok(outcome) => {
                prop_assert!(outcome.quality_bps >= r.direct_quality_bps);
                prop_assert!(outcome.priced_ucr < r.direct_cost_ucr);
            }
            Err(QualityGateError::QualityRegression { urace_bps, executor_bps }) => {
                prop_assert_eq!(executor_bps, r.direct_quality_bps);
                prop_assert!(urace_bps < executor_bps);
            }
            Err(QualityGateError::CostNonSaving { urace_ucr, executor_ucr }) => {
                prop_assert_eq!(executor_ucr, r.direct_cost_ucr);
                prop_assert!(urace_ucr >= executor_ucr);
            }
            Err(other) => prop_assert!(false, "unexpected error: {:?}", other),
        }
    }

    #[test]
    fn parity_gate_rejects_cost_non_saving(
        q in fair_quote_strat(),
    ) {
        let r = ExecutorDirectRef {
            direct_cost_ucr: 1, // trivially cost-side fail
            direct_quality_bps: 0,
            median_window_epochs: 30,
        };
        match check_quality_and_savings(&q, &r) {
            Ok(_) => prop_assert!(false, "should reject on cost"),
            Err(QualityGateError::CostNonSaving { .. }) => {}
            Err(e) => prop_assert!(false, "unexpected error: {:?}", e),
        }
    }
}
