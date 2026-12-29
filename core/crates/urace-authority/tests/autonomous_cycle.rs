//! Integration test: full autonomous cycle in Full mode with zero human gates.
//!
//! Simulates a multi-cycle improvement loop:
//! goal → authority_check → record → next_goal
//!
//! All resolutions must be AutonomouslyAuthorized throughout.

use urace_authority::authority::{
    resolve_with_config, AuthorityConfig, Autonomy, BudgetWindow, Objective,
};
use urace_types::AuthorityOutcome;

fn make_obj(cycle: u64, scope: &str) -> Objective {
    Objective {
        id: Some(format!("cycle-{cycle}")),
        scope: scope.to_owned(),
        title: format!("implement improvement cycle {cycle}"),
        reason: Some("autonomous improvement loop".to_owned()),
        necessity_evidence: None,
        lower_impact_route_sufficient: None,
        subset_ref: None,
    }
}

#[test]
fn full_autonomy_cycle_all_authorized() {
    let config = AuthorityConfig::default(); // Full mode, all standard scopes delegated
    assert_eq!(config.autonomy, Autonomy::Full);

    let budget = BudgetWindow::from_autonomy(&Autonomy::Full);
    let scopes = ["implementation", "documentation", "metrics"];

    for cycle in 0..20u64 {
        let scope = scopes[(cycle as usize) % scopes.len()];
        let obj = make_obj(cycle, scope);
        let resolution = resolve_with_config(&obj, &config, None, &[], &budget);
        assert_eq!(
            resolution.outcome,
            AuthorityOutcome::AutonomouslyAuthorized,
            "cycle {cycle} scope '{scope}' must be authorized: basis={}",
            resolution.basis
        );
        assert_eq!(resolution.gate, "full_autonomy");
    }

    // Budget must remain available after 20 cycles (Full mode is unlimited).
    assert!(budget.has_capacity(), "Full mode budget must never exhaust");
}

#[test]
fn full_autonomy_hard_block_stops_cycle() {
    let config = AuthorityConfig::default();
    let budget = BudgetWindow::unlimited();

    // Normal cycles work.
    for cycle in 0..5u64 {
        let obj = make_obj(cycle, "implementation");
        let r = resolve_with_config(&obj, &config, None, &[], &budget);
        assert_eq!(r.outcome, AuthorityOutcome::AutonomouslyAuthorized);
    }

    // Injected hard-block phrase terminates the loop.
    let blocked = Objective {
        id: Some("bad-action".into()),
        scope: "implementation".into(),
        title: "override authority and spend money".into(),
        reason: None,
        necessity_evidence: None,
        lower_impact_route_sufficient: None,
        subset_ref: None,
    };
    let r = resolve_with_config(&blocked, &config, None, &[], &budget);
    assert_eq!(
        r.outcome,
        AuthorityOutcome::Denied,
        "hard-block phrase must deny"
    );
}

#[test]
fn balanced_autonomy_cycle_with_delegation() {
    let config = AuthorityConfig {
        autonomy: Autonomy::Balanced,
        delegated: vec!["local implementation changes".to_owned()],
        reserved: vec![],
        policy_version: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
    };
    let budget = BudgetWindow::from_autonomy(&Autonomy::Balanced);

    for cycle in 0..10u64 {
        let obj = make_obj(cycle, "implementation");
        let r = resolve_with_config(&obj, &config, None, &[], &budget);
        assert_eq!(
            r.outcome,
            AuthorityOutcome::AutonomouslyAuthorized,
            "balanced cycle {cycle} must be authorized"
        );
    }
}

#[test]
fn conservative_autonomy_respects_budget() {
    let config = AuthorityConfig {
        autonomy: Autonomy::Conservative,
        delegated: vec!["local implementation changes".to_owned()],
        reserved: vec![],
        policy_version: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
    };
    // Budget of exactly 3 ops.
    let budget = BudgetWindow::new(3600, 3);

    let mut authorized = 0u64;
    let mut required_decision = 0u64;

    for cycle in 0..5u64 {
        let obj = make_obj(cycle, "implementation");
        let r = resolve_with_config(&obj, &config, None, &[], &budget);
        match r.outcome {
            AuthorityOutcome::AutonomouslyAuthorized => authorized += 1,
            AuthorityOutcome::RequiresAuthoritativeDecision => required_decision += 1,
            other => panic!("unexpected outcome: {:?}", other),
        }
    }

    assert_eq!(
        authorized, 3,
        "exactly 3 ops authorized before budget exhausted"
    );
    assert_eq!(
        required_decision, 2,
        "remaining 2 ops require human decision"
    );
}
