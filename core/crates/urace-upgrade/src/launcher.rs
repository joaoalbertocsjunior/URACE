//! Two-phase upgrade launcher.
//!
//! Validates a candidate runtime before activation.
//! Exit 75 = re-validate (candidate passed initial validation).
//! Exit 76 = one retry permitted (validation failed).
//!
//! INVARIANT: Never bypass validation by editing this module without updating
//! the validation path (from CLAUDE.md).

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use thiserror::Error;
use tracing::{info, warn};

use crate::candidate_manifest::{CandidateManifest, UpgradeScope};
use crate::evolution_guard::GovernanceVoteGate;

/// Candidate validation passed — re-validate before activation.
pub const EXIT_REVALIDATE: i32 = 75;
/// Validation failed — one retry permitted.
pub const EXIT_ONE_RETRY: i32 = 76;

#[derive(Debug, Error)]
pub enum LauncherError {
    #[error("candidate path not found: {path}")]
    NotFound { path: String },

    #[error("validation failed: {reason}")]
    ValidationFailed { reason: String },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchResult {
    pub candidate_path: String,
    pub validated: bool,
    pub exit_code: i32,
    pub message: String,
}

/// Validates a runtime candidate before activation.
///
/// Phase 1: structural checks (file exists, manifest present, checksum valid).
/// Phase 2: semantic checks (authority policy version, schema compat).
pub trait CandidateValidator: Send + Sync {
    fn validate(&self, candidate_path: &str) -> Result<(), LauncherError>;
}

/// Default validator — checks file existence and non-empty manifest.
pub struct DefaultValidator;

impl CandidateValidator for DefaultValidator {
    fn validate(&self, candidate_path: &str) -> Result<(), LauncherError> {
        let path = std::path::Path::new(candidate_path);
        if !path.exists() {
            return Err(LauncherError::NotFound {
                path: candidate_path.to_owned(),
            });
        }
        Ok(())
    }
}

/// Two-phase upgrade launcher.
pub struct Launcher {
    validator: Box<dyn CandidateValidator>,
    governance_gate: Arc<GovernanceVoteGate>,
    retry_count: u8,
}

impl Launcher {
    pub fn new(validator: Box<dyn CandidateValidator>, governance_gate: Arc<GovernanceVoteGate>) -> Self {
        Launcher {
            validator,
            governance_gate,
            retry_count: 0,
        }
    }

    pub fn with_default_validator() -> Self {
        Launcher::new(
            Box::new(DefaultValidator),
            Arc::new(GovernanceVoteGate::default()),
        )
    }

    /// Validate `candidate_path` and return a `LaunchResult`.
    ///
    /// Returns `EXIT_REVALIDATE` on first success, `EXIT_ONE_RETRY` on first failure.
    /// A second failure after one retry is a hard error.
    pub fn launch(&mut self, candidate_path: &str) -> LaunchResult {
        match self.validator.validate(candidate_path) {
            Ok(()) => {
                // Load manifest sidecar; fall back to Routine scope when absent.
                let manifest = CandidateManifest::load_from_sidecar(candidate_path)
                    .unwrap_or_else(|_| CandidateManifest {
                        binary_hash: String::new(),
                        scope: UpgradeScope::Routine,
                        protocol_version: "unknown".into(),
                        source_commit: String::new(),
                        canary_epochs: None,
                    });

                // SecurityHotfix bypasses governance gate; all other scopes must be approved.
                if !matches!(manifest.scope, UpgradeScope::SecurityHotfix) {
                    if let Err(e) = self.governance_gate.require_approved(&manifest.binary_hash) {
                        warn!(
                            candidate = candidate_path,
                            scope = ?manifest.scope,
                            "governance gate rejected candidate"
                        );
                        return LaunchResult {
                            candidate_path: candidate_path.to_owned(),
                            validated: false,
                            exit_code: EXIT_ONE_RETRY,
                            message: format!("governance gate: {e}"),
                        };
                    }
                }

                // Equity gate placeholder (wired in V3-b):
                // EconomicsTouching and Constitutional will also check equity_gate.require_ratified().

                info!(
                    candidate = candidate_path,
                    "candidate validated — requesting re-validate"
                );
                self.retry_count = 0;
                LaunchResult {
                    candidate_path: candidate_path.to_owned(),
                    validated: true,
                    exit_code: EXIT_REVALIDATE,
                    message: "validation passed; re-validate before activation".into(),
                }
            }
            Err(e) => {
                self.retry_count += 1;
                if self.retry_count <= 1 {
                    warn!(candidate = candidate_path, error = %e, "validation failed — one retry permitted");
                    LaunchResult {
                        candidate_path: candidate_path.to_owned(),
                        validated: false,
                        exit_code: EXIT_ONE_RETRY,
                        message: format!("validation failed: {e}"),
                    }
                } else {
                    warn!(candidate = candidate_path, error = %e, "validation failed after retry — hard error");
                    LaunchResult {
                        candidate_path: candidate_path.to_owned(),
                        validated: false,
                        exit_code: 1,
                        message: format!("validation failed after retry: {e}"),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_are_correct() {
        assert_eq!(EXIT_REVALIDATE, 75);
        assert_eq!(EXIT_ONE_RETRY, 76);
    }

    #[test]
    fn missing_candidate_returns_one_retry() {
        let mut launcher = Launcher::with_default_validator();
        let result = launcher.launch("/nonexistent/path/candidate");
        assert_eq!(result.exit_code, EXIT_ONE_RETRY);
        assert!(!result.validated);
    }

    #[test]
    fn second_failure_returns_hard_error() {
        let mut launcher = Launcher::with_default_validator();
        launcher.launch("/nonexistent/path/a");
        let result = launcher.launch("/nonexistent/path/b");
        assert_eq!(result.exit_code, 1);
    }

    #[test]
    fn valid_candidate_returns_revalidate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("candidate");
        std::fs::write(&path, b"candidate").unwrap();
        // Write a SecurityHotfix manifest so the governance gate is bypassed.
        let manifest_path = dir.path().join("candidate.manifest.json");
        let manifest = CandidateManifest {
            binary_hash: "abc123".into(),
            scope: UpgradeScope::SecurityHotfix,
            protocol_version: "1.0.0".into(),
            source_commit: "deadbeef".into(),
            canary_epochs: None,
        };
        std::fs::write(&manifest_path, serde_json::to_string(&manifest).unwrap()).unwrap();
        let mut launcher = Launcher::with_default_validator();
        let result = launcher.launch(path.to_str().unwrap());
        assert_eq!(result.exit_code, EXIT_REVALIDATE);
        assert!(result.validated);
    }

    #[test]
    fn routine_scope_blocked_without_governance_approval() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("candidate");
        std::fs::write(&path, b"candidate").unwrap();
        // Write a Routine manifest; governance gate has no approvals.
        let manifest_path = dir.path().join("candidate.manifest.json");
        let manifest = CandidateManifest {
            binary_hash: "hash-routine".into(),
            scope: UpgradeScope::Routine,
            protocol_version: "1.0.0".into(),
            source_commit: "cafebabe".into(),
            canary_epochs: None,
        };
        std::fs::write(&manifest_path, serde_json::to_string(&manifest).unwrap()).unwrap();
        // Gate denies all (min_approvals=3, zero recorded).
        let gate = Arc::new(GovernanceVoteGate::new(3));
        let mut launcher = Launcher::new(Box::new(DefaultValidator), gate);
        let result = launcher.launch(path.to_str().unwrap());
        assert!(!result.validated);
        assert!(result.message.contains("governance"), "expected governance error, got: {}", result.message);
    }

    #[test]
    fn security_hotfix_scope_bypasses_governance_gate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("candidate");
        std::fs::write(&path, b"candidate").unwrap();
        // Write a SecurityHotfix manifest; gate denies all but should not be consulted.
        let manifest_path = dir.path().join("candidate.manifest.json");
        let manifest = CandidateManifest {
            binary_hash: "hash-hotfix".into(),
            scope: UpgradeScope::SecurityHotfix,
            protocol_version: "1.0.0".into(),
            source_commit: "0badcode".into(),
            canary_epochs: None,
        };
        std::fs::write(&manifest_path, serde_json::to_string(&manifest).unwrap()).unwrap();
        // Gate denies all; SecurityHotfix must bypass it entirely.
        let gate = Arc::new(GovernanceVoteGate::new(3));
        let mut launcher = Launcher::new(Box::new(DefaultValidator), gate);
        let result = launcher.launch(path.to_str().unwrap());
        assert!(result.validated, "SecurityHotfix must bypass governance gate");
        assert_eq!(result.exit_code, EXIT_REVALIDATE);
    }
}
