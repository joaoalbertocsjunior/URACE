use urace_executor::{
    LifecycleFailureAction, LifecycleFailureError, LifecycleFailureHandler, LifecycleFailureMode,
    PauseReason,
};

fn handler() -> LifecycleFailureHandler {
    LifecycleFailureHandler::default()
}

// ── Original six variants ─────────────────────────────────────────────────────

#[test]
fn provider_outage_retries() {
    let mode = LifecycleFailureMode::ProviderNetworkOutage {
        provider_id: "p1".into(),
        attempt: 1,
    };
    assert!(matches!(
        handler().prescribe(&mode).unwrap(),
        LifecycleFailureAction::RetryWithBackoff { .. }
    ));
}

#[test]
fn provider_outage_exceeds_max() {
    let mode = LifecycleFailureMode::ProviderNetworkOutage {
        provider_id: "p1".into(),
        attempt: 5,
    };
    assert!(matches!(
        handler().prescribe(&mode).unwrap_err(),
        LifecycleFailureError::BackoffExceeded { .. }
    ));
}

#[test]
fn executor_crash_checkpoint_recovery() {
    let mode = LifecycleFailureMode::ExecutorCrash {
        executor_id: "ex1".into(),
        checkpoint_id: Some("ckpt-9".into()),
    };
    match handler().prescribe(&mode).unwrap() {
        LifecycleFailureAction::CheckpointRecoveryAndReassign { checkpoint_id } => {
            assert_eq!(checkpoint_id, Some("ckpt-9".into()));
        }
        _ => panic!("unexpected action"),
    }
}

#[test]
fn invalid_output_negative_evidence() {
    let mode = LifecycleFailureMode::InvalidOutputFailedGate {
        work_id: "w1".into(),
        gate_reason: "schema".into(),
    };
    assert!(matches!(
        handler().prescribe(&mode).unwrap(),
        LifecycleFailureAction::RejectAndRecordNegativeEvidence { .. }
    ));
}

#[test]
fn insufficient_evidence_defer() {
    let mode = LifecycleFailureMode::InsufficientEvidence {
        work_id: "w2".into(),
        missing_source_types: vec!["coverage".into()],
    };
    assert!(matches!(
        handler().prescribe(&mode).unwrap(),
        LifecycleFailureAction::DeferPendingVerification { .. }
    ));
}

#[test]
fn policy_violation_block_quarantine() {
    let mode = LifecycleFailureMode::PolicyScopeViolation {
        work_id: "w3".into(),
        violation_detail: "read /etc/passwd".into(),
        artifact_hash: Some("abc123".into()),
    };
    assert!(matches!(
        handler().prescribe(&mode).unwrap(),
        LifecycleFailureAction::BlockAndQuarantine { .. }
    ));
}

#[test]
fn budget_exhausted_pause() {
    let mode = LifecycleFailureMode::BudgetExhaustedOrPaused {
        work_id: "w4".into(),
        budget_remaining_usd: "0.00".into(),
        reason: PauseReason::BudgetExhausted,
    };
    assert!(matches!(
        handler().prescribe(&mode).unwrap(),
        LifecycleFailureAction::PauseAwaitingAuthorization { .. }
    ));
}

// ── New four variants ─────────────────────────────────────────────────────────

#[test]
fn content_contamination_block_quarantine_revoke() {
    let mode = LifecycleFailureMode::ContentContaminationOrPoisoning {
        work_id: "w5".into(),
        artifact_hash: "deadbeef".into(),
        contamination_type: "prompt_injection".into(),
    };
    match handler().prescribe(&mode).unwrap() {
        LifecycleFailureAction::BlockQuarantineRevoke {
            work_id,
            artifact_hash,
        } => {
            assert_eq!(work_id, "w5");
            assert_eq!(artifact_hash, "deadbeef");
        }
        _ => panic!("expected BlockQuarantineRevoke"),
    }
}

#[test]
fn consensus_failure_defer_verification() {
    let mode = LifecycleFailureMode::ConsensusFailure {
        work_id: "w6".into(),
        conflicting_validator_ids: vec!["v1".into(), "v2".into()],
    };
    match handler().prescribe(&mode).unwrap() {
        LifecycleFailureAction::DeferPendingVerification { work_id } => {
            assert_eq!(work_id, "w6");
        }
        _ => panic!("expected DeferPendingVerification"),
    }
}

#[test]
fn governance_violation_block_audit_revoke() {
    let mode = LifecycleFailureMode::GovernanceViolation {
        work_id: "w7".into(),
        violated_rule: "no-write-core".into(),
        protected_path: "/core/crates".into(),
    };
    match handler().prescribe(&mode).unwrap() {
        LifecycleFailureAction::BlockAuditRevoke {
            work_id,
            violated_rule,
            protected_path,
        } => {
            assert_eq!(work_id, "w7");
            assert_eq!(violated_rule, "no-write-core");
            assert_eq!(protected_path, "/core/crates");
        }
        _ => panic!("expected BlockAuditRevoke"),
    }
}

#[test]
fn identity_compromise_revoke_all_audit() {
    let mode = LifecycleFailureMode::IdentityCompromise {
        executor_id: "ex-bad".into(),
        evidence: "leaked signing key in logs".into(),
    };
    match handler().prescribe(&mode).unwrap() {
        LifecycleFailureAction::BlockRevokeAllAudit { executor_id } => {
            assert_eq!(executor_id, "ex-bad");
        }
        _ => panic!("expected BlockRevokeAllAudit"),
    }
}
