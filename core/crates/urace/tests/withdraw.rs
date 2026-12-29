//! Sprint 206 — urace withdraw: ledger-to-chain bridge §62z-gated.

use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use urace_authority::authority::{
    resolve_with_config, AuthorityConfig, Autonomy, BudgetWindow, Objective,
};
use urace_types::AuthorityOutcome;

fn withdraw_objective(amount: u64, to: &str) -> Objective {
    Objective {
        id: None,
        scope: "financial".into(),
        title: format!("withdraw {amount} UCR to {to} on sepolia"),
        reason: Some("operator-initiated ledger-to-chain bridge".into()),
        necessity_evidence: None,
        lower_impact_route_sufficient: Some(false),
        subset_ref: None,
    }
}

/// Without `financial_operations` delegation, the §62z gate must deny the withdrawal.
#[test]
fn withdraw_denied_without_financial_ops_delegation() {
    let obj = withdraw_objective(1_000_000, "0xDEADBEEFDEADBEEFDEADBEEFDEADBEEFDEADBEEF");
    let config = AuthorityConfig {
        autonomy: Autonomy::Full,
        delegated: vec![], // no financial_operations
        reserved: vec![],
        policy_version: Arc::new(AtomicU64::new(0)),
    };
    let budget = BudgetWindow::unlimited();
    let resolution = resolve_with_config(&obj, &config, None, &[], &budget);
    assert!(
        !matches!(resolution.outcome, AuthorityOutcome::AutonomouslyAuthorized),
        "withdraw must be denied without financial_operations delegation; got {:?}",
        resolution.outcome
    );
}

/// With `financial_operations` delegation (default config), the authority gate passes.
#[test]
fn withdraw_happy_path_credits_onchain() {
    let obj = withdraw_objective(1_000_000, "0xAAAABBBBCCCCDDDDEEEEFFFF0000111122223333");
    // AuthorityConfig::default() includes financial_operations delegation
    let config = AuthorityConfig::default();
    let budget = BudgetWindow::unlimited();
    let resolution = resolve_with_config(&obj, &config, None, &[], &budget);
    assert!(
        matches!(resolution.outcome, AuthorityOutcome::AutonomouslyAuthorized),
        "withdraw must be authorized with financial_operations delegation; got {:?}",
        resolution.outcome
    );
}
