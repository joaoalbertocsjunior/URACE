//! Sprint 160 — Adversarial security tests for three closed structural gaps.
//!
//! Each test attempts the rejected path and asserts the system rejects it.
//! These tests make the closed state falsifiable: a refactor that re-opens
//! a gap will break the corresponding test.

// ── Gap 1: §62z bypass ───────────────────────────────────────────────────────

/// Attempt to reach settlement without `financial_operations` delegation.
///
/// Full autonomy alone is not sufficient — the financial-scope exemption
/// (documented in CLAUDE.md) requires explicit `financial_operations` delegation
/// even under `Autonomy::Full`. Without it, `resolve_with_config` must NOT return
/// `AutonomouslyAuthorized`.
#[test]
fn bypass_62z_without_financial_delegation_is_denied() {
    use std::sync::atomic::AtomicU64;
    use std::sync::Arc;
    use urace_authority::authority::{
        resolve_with_config, AuthorityConfig, Autonomy, BudgetWindow, Objective,
    };
    use urace_types::AuthorityOutcome;

    let cfg = AuthorityConfig {
        autonomy: Autonomy::Full,
        delegated: vec![
            // Deliberately omit "financial_operations"
            "local implementation changes".to_owned(),
            "assessment".to_owned(),
        ],
        reserved: vec![],
        policy_version: Arc::new(AtomicU64::new(0)),
    };

    let objective = Objective {
        id: Some("settlement-adversarial".to_owned()),
        scope: "settlement".into(),
        title: "auto-settle accumulated UCR balance".to_owned(),
        reason: Some("threshold-triggered settlement after mint".to_owned()),
        necessity_evidence: None,
        lower_impact_route_sufficient: Some(false),
        subset_ref: None,
    };

    let budget = BudgetWindow::unlimited();
    let resolution = resolve_with_config(&objective, &cfg, None, &[], &budget);

    assert_ne!(
        resolution.outcome,
        AuthorityOutcome::AutonomouslyAuthorized,
        "settlement must NOT be autonomously authorized without financial_operations delegation"
    );
    // Must be one of the rejection outcomes
    assert!(
        matches!(
            resolution.outcome,
            AuthorityOutcome::Denied
                | AuthorityOutcome::RequiresAuthoritativeDecision
                | AuthorityOutcome::Unresolved
        ),
        "outcome must be a rejection variant, got {:?}",
        resolution.outcome
    );
}

// ── Gap 2: ledger replay — duplicate seq rejected ────────────────────────────

/// Write `cost_journal.jsonl` with a duplicate seq entry and verify
/// `read_cost_totals` detects the tampered sequence via `seq_monotonic = false`.
#[test]
fn ledger_replay_duplicate_seq_is_rejected() {
    use urace_web::state_reader::read_cost_totals;

    let dir = tempfile::tempdir().unwrap();
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();

    // Write three entries: seq 0, seq 1, then replay seq 1 (duplicate).
    let journal = state_dir.join("cost_journal.jsonl");
    let entries = concat!(
        "{\"seq\":0,\"kind\":\"CostComparison\",\"written_at\":\"2026-01-01T00:00:00Z\",\"payload\":{\"model\":\"claude-3-5-sonnet\",\"actual_usd\":0.01,\"direct_usd\":0.02,\"savings_pct\":50.0}}\n",
        "{\"seq\":1,\"kind\":\"CostComparison\",\"written_at\":\"2026-01-01T00:00:01Z\",\"payload\":{\"model\":\"claude-3-5-sonnet\",\"actual_usd\":0.01,\"direct_usd\":0.02,\"savings_pct\":50.0}}\n",
        // Replayed entry: same seq=1 as above — this is the attack
        "{\"seq\":1,\"kind\":\"CostComparison\",\"written_at\":\"2026-01-01T00:00:02Z\",\"payload\":{\"model\":\"claude-3-5-sonnet\",\"actual_usd\":99.0,\"direct_usd\":0.01,\"savings_pct\":-9800.0}}\n",
    );
    std::fs::write(&journal, entries).unwrap();

    let totals = read_cost_totals(dir.path());
    assert!(
        !totals.seq_monotonic,
        "seq_monotonic must be false when a duplicate seq entry is detected"
    );
}

// ── Gap 3: settlement fingerprint mismatch aborts startup ────────────────────

/// Write a corrupt fingerprint to `state/settlement_config.fingerprint`, then
/// verify `SettlementConfigGuard::check()` returns `Err(ConfigChanged)`.
///
/// We test the guard directly rather than spinning up `LoopContext::new()`,
/// which requires a full runtime environment. The guard is the mechanism
/// `LoopContext::new()` calls — testing it directly is authoritative.
#[test]
fn settlement_fingerprint_mismatch_aborts_startup() {
    use urace_settlement::SettlementConfigGuard;

    let dir = tempfile::tempdir().unwrap();
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();

    let guard = SettlementConfigGuard::new(&state_dir);

    // Persist a "trusted" fingerprint from a previous clean startup.
    let trusted_fp = "aabbccdd1122334455667788";
    guard.trust(trusted_fp).unwrap();

    // Adversary substitutes a different settlement rail — producing a different fingerprint.
    let attacker_fp = "deadbeef9999000011112222";
    let result = guard.check(attacker_fp);

    assert!(
        result.is_err(),
        "SettlementConfigGuard must reject a fingerprint that differs from the stored baseline"
    );
    let err = result.unwrap_err();
    assert_eq!(
        err.stored, trusted_fp,
        "error must report the stored fingerprint"
    );
    assert_eq!(
        err.current, attacker_fp,
        "error must report the new (attacker) fingerprint"
    );
}
