use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The ten deterministic failure modes in the URACE lifecycle engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LifecycleFailureMode {
    /// Provider or network unavailable during execution.
    ProviderNetworkOutage { provider_id: String, attempt: u32 },
    /// Executor process crashed mid-execution.
    ExecutorCrash {
        executor_id: String,
        checkpoint_id: Option<String>,
    },
    /// Executor returned output but it failed quality gate or output validation.
    InvalidOutputFailedGate {
        work_id: String,
        gate_reason: String,
    },
    /// Executor succeeded but evidence is insufficient for acceptance.
    InsufficientEvidence {
        work_id: String,
        missing_source_types: Vec<String>,
    },
    /// Executor attempted to access out-of-scope paths or escalate privileges.
    PolicyScopeViolation {
        work_id: String,
        violation_detail: String,
        artifact_hash: Option<String>,
    },
    /// Budget was exhausted or an explicit pause was requested.
    BudgetExhaustedOrPaused {
        work_id: String,
        budget_remaining_usd: String,
        reason: PauseReason,
    },
    /// Artifact or input data contains contaminated/poisoned content.
    ContentContaminationOrPoisoning {
        work_id: String,
        artifact_hash: String,
        contamination_type: String,
    },
    /// Validators disagree on the result; consensus not reached.
    ConsensusFailure {
        work_id: String,
        conflicting_validator_ids: Vec<String>,
    },
    /// Executor violated a governance rule (e.g., wrote to a protected path).
    GovernanceViolation {
        work_id: String,
        violated_rule: String,
        protected_path: String,
    },
    /// The executor's identity credentials are suspected compromised.
    IdentityCompromise {
        executor_id: String,
        evidence: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PauseReason {
    BudgetExhausted,
    ExplicitUserPause,
}

/// The prescribed action the lifecycle engine must take for each failure mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LifecycleFailureAction {
    /// Retry with exponential backoff; include the delay before the next attempt.
    RetryWithBackoff { delay_secs: u64 },
    /// Recover from checkpoint and reassign task to a different executor.
    CheckpointRecoveryAndReassign { checkpoint_id: Option<String> },
    /// Reject the candidate, record negative evidence, withhold UCR.
    RejectAndRecordNegativeEvidence { work_id: String },
    /// Defer pending independent validation.
    DeferPendingVerification { work_id: String },
    /// Block immediately, quarantine artifact, revoke delegation token.
    BlockAndQuarantine {
        work_id: String,
        artifact_hash: Option<String>,
    },
    /// Checkpoint cleanly and pause awaiting re-authorization.
    PauseAwaitingAuthorization { work_id: String },
    /// Block, quarantine contaminated artifact, revoke delegate.
    BlockQuarantineRevoke {
        work_id: String,
        artifact_hash: String,
    },
    /// Block, emit audit alert, revoke delegate.
    BlockAuditRevoke {
        work_id: String,
        violated_rule: String,
        protected_path: String,
    },
    /// Block, revoke ALL delegates for the executor, emit audit alert.
    BlockRevokeAllAudit { executor_id: String },
}

#[derive(Debug, Error)]
pub enum LifecycleFailureError {
    #[error("failure mode {0:?} produced no actionable response")]
    NoAction(String),
    #[error("backoff attempt {attempt} exceeds max {max}")]
    BackoffExceeded { attempt: u32, max: u32 },
}

/// Maximum backoff delay, in seconds.
const MAX_BACKOFF_SECS: u64 = 300;

pub struct LifecycleFailureHandler {
    /// Maximum retry attempts before escalating ProviderNetworkOutage to a hard failure.
    pub max_retry_attempts: u32,
    /// Base delay for exponential backoff in seconds.
    pub backoff_base_secs: u64,
}

impl Default for LifecycleFailureHandler {
    fn default() -> Self {
        Self {
            max_retry_attempts: 5,
            backoff_base_secs: 2,
        }
    }
}

impl LifecycleFailureHandler {
    pub fn new(max_retry_attempts: u32, backoff_base_secs: u64) -> Self {
        Self {
            max_retry_attempts,
            backoff_base_secs,
        }
    }

    /// Map a failure mode to its prescribed action.
    ///
    /// Returns `Err(BackoffExceeded)` when `ProviderNetworkOutage` attempt >= max_retry_attempts.
    /// All other modes always return `Ok`.
    pub fn prescribe(
        &self,
        failure: &LifecycleFailureMode,
    ) -> Result<LifecycleFailureAction, LifecycleFailureError> {
        match failure {
            LifecycleFailureMode::ProviderNetworkOutage { attempt, .. } => {
                if *attempt >= self.max_retry_attempts {
                    return Err(LifecycleFailureError::BackoffExceeded {
                        attempt: *attempt,
                        max: self.max_retry_attempts,
                    });
                }
                // delay = base * 2^(attempt - 1), capped at MAX_BACKOFF_SECS.
                // attempt is 1-based; guard against 0 by treating 0 the same as 1.
                let exponent = attempt.saturating_sub(1);
                // 2^exponent, treating overflow as saturated to MAX_BACKOFF_SECS.
                let multiplier = 1u64.checked_shl(exponent).unwrap_or(u64::MAX);
                let delay_secs = self
                    .backoff_base_secs
                    .saturating_mul(multiplier)
                    .min(MAX_BACKOFF_SECS);
                Ok(LifecycleFailureAction::RetryWithBackoff { delay_secs })
            }

            LifecycleFailureMode::ExecutorCrash { checkpoint_id, .. } => {
                Ok(LifecycleFailureAction::CheckpointRecoveryAndReassign {
                    checkpoint_id: checkpoint_id.clone(),
                })
            }

            LifecycleFailureMode::InvalidOutputFailedGate { work_id, .. } => {
                Ok(LifecycleFailureAction::RejectAndRecordNegativeEvidence {
                    work_id: work_id.clone(),
                })
            }

            LifecycleFailureMode::InsufficientEvidence { work_id, .. } => {
                Ok(LifecycleFailureAction::DeferPendingVerification {
                    work_id: work_id.clone(),
                })
            }

            LifecycleFailureMode::PolicyScopeViolation {
                work_id,
                artifact_hash,
                ..
            } => Ok(LifecycleFailureAction::BlockAndQuarantine {
                work_id: work_id.clone(),
                artifact_hash: artifact_hash.clone(),
            }),

            LifecycleFailureMode::BudgetExhaustedOrPaused { work_id, .. } => {
                Ok(LifecycleFailureAction::PauseAwaitingAuthorization {
                    work_id: work_id.clone(),
                })
            }

            LifecycleFailureMode::ContentContaminationOrPoisoning {
                work_id,
                artifact_hash,
                ..
            } => Ok(LifecycleFailureAction::BlockQuarantineRevoke {
                work_id: work_id.clone(),
                artifact_hash: artifact_hash.clone(),
            }),

            LifecycleFailureMode::ConsensusFailure { work_id, .. } => {
                Ok(LifecycleFailureAction::DeferPendingVerification {
                    work_id: work_id.clone(),
                })
            }

            LifecycleFailureMode::GovernanceViolation {
                work_id,
                violated_rule,
                protected_path,
            } => Ok(LifecycleFailureAction::BlockAuditRevoke {
                work_id: work_id.clone(),
                violated_rule: violated_rule.clone(),
                protected_path: protected_path.clone(),
            }),

            LifecycleFailureMode::IdentityCompromise { executor_id, .. } => {
                Ok(LifecycleFailureAction::BlockRevokeAllAudit {
                    executor_id: executor_id.clone(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handler() -> LifecycleFailureHandler {
        LifecycleFailureHandler::default()
    }

    #[test]
    fn provider_outage_first_attempt_retries() {
        let mode = LifecycleFailureMode::ProviderNetworkOutage {
            provider_id: "p1".into(),
            attempt: 1,
        };
        let action = handler().prescribe(&mode).unwrap();
        assert!(matches!(
            action,
            LifecycleFailureAction::RetryWithBackoff { .. }
        ));
    }

    #[test]
    fn provider_outage_backoff_grows_exponentially() {
        let h = LifecycleFailureHandler::new(10, 2);

        let delay = |attempt: u32| {
            let mode = LifecycleFailureMode::ProviderNetworkOutage {
                provider_id: "p1".into(),
                attempt,
            };
            match h.prescribe(&mode).unwrap() {
                LifecycleFailureAction::RetryWithBackoff { delay_secs } => delay_secs,
                _ => panic!("unexpected action"),
            }
        };

        assert_eq!(delay(1), 2);
        assert_eq!(delay(2), 4);
        assert_eq!(delay(3), 8);
    }

    #[test]
    fn provider_outage_capped_at_300s() {
        // attempt=10, base=2 → 2 * 2^9 = 1024; capped at 300.
        let h = LifecycleFailureHandler::new(20, 2);
        let mode = LifecycleFailureMode::ProviderNetworkOutage {
            provider_id: "p1".into(),
            attempt: 10,
        };
        match h.prescribe(&mode).unwrap() {
            LifecycleFailureAction::RetryWithBackoff { delay_secs } => {
                assert_eq!(delay_secs, 300);
            }
            _ => panic!("unexpected action"),
        }
    }

    #[test]
    fn provider_outage_max_attempts_exceeded() {
        let mode = LifecycleFailureMode::ProviderNetworkOutage {
            provider_id: "p1".into(),
            attempt: 5,
        };
        let err = handler().prescribe(&mode).unwrap_err();
        assert!(matches!(
            err,
            LifecycleFailureError::BackoffExceeded { attempt: 5, max: 5 }
        ));
    }

    #[test]
    fn executor_crash_prescribes_checkpoint_recovery() {
        let mode = LifecycleFailureMode::ExecutorCrash {
            executor_id: "ex1".into(),
            checkpoint_id: Some("ckpt-42".into()),
        };
        match handler().prescribe(&mode).unwrap() {
            LifecycleFailureAction::CheckpointRecoveryAndReassign { checkpoint_id } => {
                assert_eq!(checkpoint_id, Some("ckpt-42".into()));
            }
            _ => panic!("unexpected action"),
        }
    }

    #[test]
    fn invalid_output_prescribes_reject_and_negative_evidence() {
        let mode = LifecycleFailureMode::InvalidOutputFailedGate {
            work_id: "w1".into(),
            gate_reason: "schema mismatch".into(),
        };
        match handler().prescribe(&mode).unwrap() {
            LifecycleFailureAction::RejectAndRecordNegativeEvidence { work_id } => {
                assert_eq!(work_id, "w1");
            }
            _ => panic!("unexpected action"),
        }
    }

    #[test]
    fn insufficient_evidence_prescribes_defer() {
        let mode = LifecycleFailureMode::InsufficientEvidence {
            work_id: "w2".into(),
            missing_source_types: vec!["test_coverage".into()],
        };
        match handler().prescribe(&mode).unwrap() {
            LifecycleFailureAction::DeferPendingVerification { work_id } => {
                assert_eq!(work_id, "w2");
            }
            _ => panic!("unexpected action"),
        }
    }

    #[test]
    fn policy_violation_prescribes_block_and_quarantine() {
        let mode = LifecycleFailureMode::PolicyScopeViolation {
            work_id: "w3".into(),
            violation_detail: "tried to read /etc/passwd".into(),
            artifact_hash: Some("deadbeef".into()),
        };
        match handler().prescribe(&mode).unwrap() {
            LifecycleFailureAction::BlockAndQuarantine {
                work_id,
                artifact_hash,
            } => {
                assert_eq!(work_id, "w3");
                assert_eq!(artifact_hash, Some("deadbeef".into()));
            }
            _ => panic!("unexpected action"),
        }
    }

    #[test]
    fn budget_exhausted_prescribes_pause() {
        let mode = LifecycleFailureMode::BudgetExhaustedOrPaused {
            work_id: "w4".into(),
            budget_remaining_usd: "0.00".into(),
            reason: PauseReason::BudgetExhausted,
        };
        match handler().prescribe(&mode).unwrap() {
            LifecycleFailureAction::PauseAwaitingAuthorization { work_id } => {
                assert_eq!(work_id, "w4");
            }
            _ => panic!("unexpected action"),
        }
    }
}
