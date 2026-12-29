//! Sprint 195 — Combined settlement proof: §62z + adversarial.
//!
//! Five tests covering the full settlement trust surface:
//! 1. Lightning happy path: financial_operations delegation → AutonomouslyAuthorized
//! 2. EVM happy path: same delegation check for EVM scope
//! 3. Denial path: no delegation → outcome is not AutonomouslyAuthorized
//! 4. Rail substitution: tampered fingerprint → ConfigChanged error
//! 5. Concurrent settlement: 10 threads → exactly 1 wins, rest get AlreadySettling

use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use urace_authority::authority::{resolve_with_config, AuthorityConfig, Autonomy, Objective};
use urace_settlement::config_guard::SettlementConfigGuard;
use urace_settlement::settlement_manager::{SettlementConfig, SettlementManager};
use urace_settlement::SettlementError;
use urace_types::AuthorityOutcome;

fn settlement_objective(scope: &str) -> Objective {
    Objective {
        id: Some("test-settlement".into()),
        scope: scope.into(),
        title: "test settlement payment".into(),
        reason: Some("combined proof test".into()),
        necessity_evidence: None,
        lower_impact_route_sufficient: Some(false),
        subset_ref: None,
    }
}

fn config_with_delegation() -> AuthorityConfig {
    AuthorityConfig {
        autonomy: Autonomy::Full,
        delegated: vec!["financial_operations".into()],
        reserved: vec![],
        policy_version: Arc::new(AtomicU64::new(0)),
    }
}

fn config_without_delegation() -> AuthorityConfig {
    AuthorityConfig {
        autonomy: Autonomy::Full,
        delegated: vec![],
        reserved: vec![],
        policy_version: Arc::new(AtomicU64::new(0)),
    }
}

/// 1. Lightning happy path: financial_operations delegation → AutonomouslyAuthorized.
#[test]
fn lightning_happy_path_authorized() {
    let obj = settlement_objective("settlement");
    let cfg = config_with_delegation();
    let budget = urace_authority::BudgetWindow::from_autonomy(&cfg.autonomy);
    let result = resolve_with_config(&obj, &cfg, None, &[], &budget);
    assert_eq!(
        result.outcome,
        AuthorityOutcome::AutonomouslyAuthorized,
        "settlement with financial_operations delegation must be AutonomouslyAuthorized"
    );
}

/// 2. EVM happy path: same §62z delegation check passes for EVM scope.
#[test]
fn evm_happy_path_authorized() {
    // EVM settlement also uses scope "settlement" — same authority path.
    let obj = settlement_objective("settlement");
    let cfg = config_with_delegation();
    let budget = urace_authority::BudgetWindow::from_autonomy(&cfg.autonomy);
    let result = resolve_with_config(&obj, &cfg, None, &[], &budget);
    assert_eq!(
        result.outcome,
        AuthorityOutcome::AutonomouslyAuthorized,
        "EVM settlement must be AutonomouslyAuthorized with financial_operations delegation"
    );

    // Cross-check: the settlement manager EVM rail builds correctly.
    let manager = SettlementManager::from_config(
        &[
            ("settlement_rail".to_string(), serde_json::json!("evm")),
            (
                "evm_rpc_url".to_string(),
                serde_json::json!("http://localhost:9999"),
            ),
            (
                "evm_contract_address".to_string(),
                serde_json::json!("0xdeadbeef"),
            ),
        ]
        .into_iter()
        .collect(),
    )
    .unwrap();
    assert!(
        manager.evm.is_some(),
        "evm field must be populated for rail=evm"
    );
}

/// 3. Denial path: no financial_operations delegation → outcome is not AutonomouslyAuthorized.
#[test]
fn lightning_denied_no_delegation() {
    let obj = settlement_objective("settlement");
    let cfg = config_without_delegation();
    let budget = urace_authority::BudgetWindow::from_autonomy(&cfg.autonomy);
    let result = resolve_with_config(&obj, &cfg, None, &[], &budget);
    assert_ne!(
        result.outcome,
        AuthorityOutcome::AutonomouslyAuthorized,
        "settlement without financial_operations delegation must NOT be AutonomouslyAuthorized"
    );
}

/// 4. Rail substitution: writing one fingerprint then checking with a different value
/// returns ConfigChanged, aborting the startup path.
#[test]
fn rail_substitution_fingerprint_abort() {
    let dir = tempfile::tempdir().unwrap();
    let guard = SettlementConfigGuard::new(dir.path());

    // Persist the original trusted fingerprint.
    let original_cfg = SettlementConfig {
        rail: "managed_lightning".into(),
        ..SettlementConfig::default()
    };
    let original_fp = SettlementManager::runtime_fingerprint(&original_cfg);
    guard.trust(&original_fp).expect("trust must succeed");

    // Operator changes rail to evm without deleting fingerprint.
    let substituted_cfg = SettlementConfig {
        rail: "evm".into(),
        evm_rpc_url: Some("http://attacker.example.com".into()),
        evm_contract_address: Some("0xevil".into()),
        ..SettlementConfig::default()
    };
    let substituted_fp = SettlementManager::runtime_fingerprint(&substituted_cfg);

    // check() must detect the mismatch.
    let err = guard
        .check(&substituted_fp)
        .expect_err("fingerprint mismatch must return Err");
    assert_eq!(
        err.stored, original_fp,
        "stored fingerprint must match original"
    );
    assert_eq!(
        err.current, substituted_fp,
        "current fingerprint must match substituted"
    );
}

/// 5. Concurrent settlement: 10 threads call try_settle() simultaneously.
/// Exactly one wins; the rest get AlreadySettling.
#[test]
fn concurrent_settlement_one_winner() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let manager =
        Arc::new(SettlementManager::from_config(&std::collections::HashMap::new()).unwrap());
    let winners = Arc::new(AtomicUsize::new(0));
    let already_settling = Arc::new(AtomicUsize::new(0));

    let mut handles = Vec::new();
    for _ in 0..10 {
        let m = Arc::clone(&manager);
        let w = Arc::clone(&winners);
        let a = Arc::clone(&already_settling);
        handles.push(std::thread::spawn(move || {
            match m.try_settle(100, "peer-x", "work-concurrent") {
                Ok(_) => {
                    w.fetch_add(1, Ordering::Relaxed);
                }
                Err(SettlementError::AlreadySettling) => {
                    a.fetch_add(1, Ordering::Relaxed);
                }
                Err(e) => panic!("unexpected error: {e}"),
            }
        }));
    }
    for h in handles {
        h.join().expect("thread must not panic");
    }

    assert_eq!(
        winners.load(Ordering::Relaxed),
        1,
        "exactly one thread must win the settlement lock"
    );
    assert_eq!(
        already_settling.load(Ordering::Relaxed),
        9,
        "the other 9 must get AlreadySettling"
    );
}
