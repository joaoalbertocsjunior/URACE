//! Cycle 40 Sprints 274–276 — Definition-of-Done proof.

use urace::dod_proof::{all_dod_met, cycle_40_dod};

#[test]
fn all_dod_criteria_met() {
    let criteria = cycle_40_dod();
    assert!(all_dod_met(&criteria), "all DoD criteria must be met");
}

#[test]
fn dod_has_expected_criterion_count() {
    let criteria = cycle_40_dod();
    // 10 criteria covering authority, ledger, settlement, executor, KPI, OTel, policy, provenance
    assert_eq!(criteria.len(), 10);
}

#[test]
fn dod_no_unmet_criteria() {
    let criteria = cycle_40_dod();
    let unmet: Vec<&str> = criteria.iter().filter(|c| !c.met).map(|c| c.name).collect();
    assert!(unmet.is_empty(), "unmet criteria: {unmet:?}");
}

#[test]
fn dod_includes_authority_criterion() {
    let criteria = cycle_40_dod();
    let has_authority = criteria
        .iter()
        .any(|c| c.name.contains("Authority") || c.name.contains("authority"));
    assert!(
        has_authority,
        "DoD must include an authority boundary criterion"
    );
}

#[test]
fn dod_includes_settlement_criterion() {
    let criteria = cycle_40_dod();
    let has_settlement = criteria
        .iter()
        .any(|c| c.name.contains("Settlement") || c.name.contains("settlement"));
    assert!(has_settlement, "DoD must include a settlement criterion");
}
