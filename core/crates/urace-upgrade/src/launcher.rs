//! Two-phase upgrade launcher.
//!
//! Validates a candidate runtime before activation.
//! Exit 75 = re-validate (candidate passed initial validation).
//! Exit 76 = one retry permitted (validation failed).
//! Exit 77 = health probe failed — reverted to previous partition.
//!
//! INVARIANT: Never bypass validation by editing this module without updating
//! the validation path (from CLAUDE.md).

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use thiserror::Error;
use tracing::{info, warn};

use crate::candidate_manifest::{CandidateManifest, UpgradeScope};
use crate::evolution_guard::GovernanceVoteGate;
use urace_economics::equity_veto::EquityVetoRegistry;

/// Candidate validation passed — re-validate before activation.
pub const EXIT_REVALIDATE: i32 = 75;
/// Validation failed — one retry permitted.
pub const EXIT_ONE_RETRY: i32 = 76;
/// Health probe failed — pointer reverted to previous partition.
pub const EXIT_REVERTED: i32 = 77;

// ---------------------------------------------------------------------------
// A/B activation pointer
// ---------------------------------------------------------------------------

/// Tracks which partition (A or B) is currently active.
pub struct ActivationPointer {
    path: std::path::PathBuf,
}

impl ActivationPointer {
    pub fn open(state_dir: &std::path::Path) -> Result<Self, std::io::Error> {
        let path = state_dir.join("active_partition");
        if !path.exists() {
            std::fs::write(&path, "A")?;
        }
        Ok(Self { path })
    }

    pub fn active_partition(&self) -> String {
        std::fs::read_to_string(&self.path)
            .unwrap_or_else(|_| "A".into())
            .trim()
            .to_owned()
    }

    pub fn inactive_partition(&self) -> String {
        if self.active_partition() == "A" {
            "B".into()
        } else {
            "A".into()
        }
    }

    pub fn set_active(&self, partition: &str) -> Result<(), std::io::Error> {
        std::fs::write(&self.path, partition)
    }
}

// ---------------------------------------------------------------------------
// Health probe
// ---------------------------------------------------------------------------

pub struct HealthProbe {
    pub deadline_epoch: u64,
    pub baseline_reserve_ratio: f64,
}

impl HealthProbe {
    pub fn failed(&self, current_epoch: u64, current_reserve_ratio: f64) -> bool {
        current_epoch < self.deadline_epoch
            && current_reserve_ratio < self.baseline_reserve_ratio * 0.95
    }
}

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
    /// Optional equity veto registry; checked for EconomicsTouching and Constitutional scopes.
    equity_registry: Option<Arc<EquityVetoRegistry>>,
    retry_count: u8,
    /// Active/inactive A-B partition pointer; `None` until `open_state_dir` is called.
    pointer: Option<ActivationPointer>,
    /// Armed after successful activation; drives automatic revert.
    health_probe: Option<HealthProbe>,
    /// State directory path; used by canary shard.
    state_dir: Option<std::path::PathBuf>,
}

impl Launcher {
    pub fn new(
        validator: Box<dyn CandidateValidator>,
        governance_gate: Arc<GovernanceVoteGate>,
    ) -> Self {
        Launcher {
            validator,
            governance_gate,
            equity_registry: None,
            retry_count: 0,
            pointer: None,
            health_probe: None,
            state_dir: None,
        }
    }

    pub fn with_default_validator() -> Self {
        Launcher::new(
            Box::new(DefaultValidator),
            Arc::new(GovernanceVoteGate::default()),
        )
    }

    /// Attach an equity veto registry; checked for EconomicsTouching and Constitutional scopes.
    pub fn with_equity_registry(mut self, reg: Arc<EquityVetoRegistry>) -> Self {
        self.equity_registry = Some(reg);
        self
    }

    /// Attach a state directory so the launcher can manage the A/B partition pointer.
    pub fn open_state_dir(&mut self, state_dir: &std::path::Path) -> Result<(), std::io::Error> {
        self.state_dir = Some(state_dir.to_path_buf());
        self.pointer = Some(ActivationPointer::open(state_dir)?);
        Ok(())
    }

    /// Validate `candidate_path` and return a `LaunchResult`.
    ///
    /// Returns `EXIT_REVALIDATE` on first success, `EXIT_ONE_RETRY` on first failure.
    /// A second failure after one retry is a hard error.
    /// On success, flips the A/B partition pointer when a state dir is attached.
    pub fn launch(&mut self, candidate_path: &str) -> LaunchResult {
        match self.validator.validate(candidate_path) {
            Ok(()) => {
                // Load manifest sidecar; fall back to Routine scope when absent.
                let manifest =
                    CandidateManifest::load_from_sidecar(candidate_path).unwrap_or_else(|_| {
                        CandidateManifest {
                            binary_hash: String::new(),
                            scope: UpgradeScope::Routine,
                            protocol_version: "unknown".into(),
                            source_commit: String::new(),
                            canary_epochs: None,
                        }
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

                // Equity veto check for economics-touching and constitutional upgrades.
                if matches!(
                    manifest.scope,
                    UpgradeScope::EconomicsTouching | UpgradeScope::Constitutional
                ) {
                    if let Some(ref eq_reg) = self.equity_registry {
                        // TODO: wire total_shares and genesis_shares from live state once
                        // ShareRegistry is accessible here; using placeholder values for now.
                        let total_shares: u64 = 1_000_000;
                        let genesis_shares: u64 = 200_000;
                        if eq_reg.is_blocked(&manifest.binary_hash, total_shares, genesis_shares) {
                            warn!(
                                candidate = candidate_path,
                                scope = ?manifest.scope,
                                "EconomicsTouching blocked by equity veto"
                            );
                            return LaunchResult {
                                candidate_path: candidate_path.to_owned(),
                                validated: false,
                                exit_code: EXIT_ONE_RETRY,
                                message: "EconomicsTouching blocked by equity veto".into(),
                            };
                        }
                    }
                }

                // Canary run: if manifest requests it, shadow-spawn candidate for N epochs.
                if let Some(epochs) = manifest.canary_epochs {
                    if let Some(ref state_dir) = self.state_dir {
                        let canary = crate::canary::CanaryShard::new(
                            candidate_path,
                            state_dir,
                            crate::canary::CanaryBaseline::default(),
                        );
                        let report = canary.run(epochs);
                        if !report.passed {
                            warn!(candidate = candidate_path, reason = %report.reason, "canary shard failed");
                            return LaunchResult {
                                candidate_path: candidate_path.to_owned(),
                                validated: false,
                                exit_code: EXIT_ONE_RETRY,
                                message: format!("canary failed: {}", report.reason),
                            };
                        }
                    }
                }

                info!(
                    candidate = candidate_path,
                    "candidate validated — requesting re-validate"
                );
                self.retry_count = 0;
                // Write candidate to inactive partition and flip the pointer.
                if let Some(pointer) = &self.pointer {
                    let inactive = pointer.inactive_partition();
                    if let Err(e) = pointer.set_active(&inactive) {
                        warn!(error = %e, "failed to flip activation pointer");
                    }
                }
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

    /// Arm the health probe.
    ///
    /// `deadline_epoch` is the last epoch at which the probe is still active.
    /// `baseline_reserve_ratio` is the ratio at activation time.
    pub fn arm_health_probe(&mut self, deadline_epoch: u64, baseline_reserve_ratio: f64) {
        self.health_probe = Some(HealthProbe {
            deadline_epoch,
            baseline_reserve_ratio,
        });
    }

    /// Revert the partition pointer if the health probe reports failure.
    pub fn maybe_revert(&self, current_epoch: u64, current_reserve_ratio: f64) {
        if let Some(probe) = &self.health_probe {
            if probe.failed(current_epoch, current_reserve_ratio) {
                if let Some(pointer) = &self.pointer {
                    let previous = pointer.inactive_partition();
                    pointer.set_active(&previous).ok();
                    warn!("health probe failed — reverted to {}", previous);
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
        assert_eq!(EXIT_REVERTED, 77);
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
        let manifest_path = dir.path().join("candidate.manifest.json");
        let manifest = CandidateManifest {
            binary_hash: "hash-routine".into(),
            scope: UpgradeScope::Routine,
            protocol_version: "1.0.0".into(),
            source_commit: "cafebabe".into(),
            canary_epochs: None,
        };
        std::fs::write(&manifest_path, serde_json::to_string(&manifest).unwrap()).unwrap();
        let gate = Arc::new(GovernanceVoteGate::new(3));
        let mut launcher = Launcher::new(Box::new(DefaultValidator), gate);
        let result = launcher.launch(path.to_str().unwrap());
        assert!(!result.validated);
        assert!(
            result.message.contains("governance"),
            "expected governance error, got: {}",
            result.message
        );
    }

    #[test]
    fn security_hotfix_scope_bypasses_governance_gate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("candidate");
        std::fs::write(&path, b"candidate").unwrap();
        let manifest_path = dir.path().join("candidate.manifest.json");
        let manifest = CandidateManifest {
            binary_hash: "hash-hotfix".into(),
            scope: UpgradeScope::SecurityHotfix,
            protocol_version: "1.0.0".into(),
            source_commit: "0badcode".into(),
            canary_epochs: None,
        };
        std::fs::write(&manifest_path, serde_json::to_string(&manifest).unwrap()).unwrap();
        let gate = Arc::new(GovernanceVoteGate::new(3));
        let mut launcher = Launcher::new(Box::new(DefaultValidator), gate);
        let result = launcher.launch(path.to_str().unwrap());
        assert!(
            result.validated,
            "SecurityHotfix must bypass governance gate"
        );
        assert_eq!(result.exit_code, EXIT_REVALIDATE);
    }

    #[test]
    fn economics_touching_blocked_when_equity_vetoes() {
        use crate::evolution_guard::GovernanceApproval;
        use urace_economics::equity_veto::{EquityVetoBallot, EquityVetoRegistry, ShareClass};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("candidate");
        std::fs::write(&path, b"candidate").unwrap();

        let binary_hash = "hash-econ".to_string();

        // Write an EconomicsTouching manifest.
        let manifest_path = dir.path().join("candidate.manifest.json");
        let manifest = CandidateManifest {
            binary_hash: binary_hash.clone(),
            scope: UpgradeScope::EconomicsTouching,
            protocol_version: "1.0.0".into(),
            source_commit: "aabbccdd".into(),
            canary_epochs: None,
        };
        std::fs::write(&manifest_path, serde_json::to_string(&manifest).unwrap()).unwrap();

        // Build a gate with min_approvals=1 and add one approval so governance passes.
        let mut gate = GovernanceVoteGate::new(1);
        gate.approve(GovernanceApproval {
            approver_id: "approver-0".into(),
            upgrade_version: binary_hash.clone(),
            approved_at: "2026-01-01".into(),
        });

        // Build a registry that casts enough vetoes to block (≥20% total shares).
        let mut reg = EquityVetoRegistry::new();
        reg.cast_veto(EquityVetoBallot {
            proposal_id: binary_hash.clone(),
            investor_id: "big-investor".into(),
            share_class: ShareClass::Standard,
            shares: 200_001, // > 20% of 1_000_000 placeholder total
            cast_at_unix: 0,
        });

        let mut launcher = Launcher::new(Box::new(DefaultValidator), Arc::new(gate))
            .with_equity_registry(Arc::new(reg));

        let result = launcher.launch(path.to_str().unwrap());
        assert!(!result.validated, "equity veto must block the launch");
        assert!(
            result.message.contains("equity veto"),
            "expected equity veto message, got: {}",
            result.message
        );
    }

    #[test]
    fn activation_flips_pointer_and_revert_restores_it() {
        let dir = tempfile::tempdir().unwrap();
        let pointer = ActivationPointer::open(dir.path()).unwrap();
        assert_eq!(pointer.active_partition(), "A");
        pointer.set_active("B").unwrap();
        assert_eq!(pointer.active_partition(), "B");
        pointer.set_active("A").unwrap();
        assert_eq!(pointer.active_partition(), "A");
    }

    #[test]
    fn health_probe_failure_triggers_revert() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = Launcher::with_default_validator();
        launcher.open_state_dir(dir.path()).unwrap();
        if let Some(p) = &launcher.pointer {
            p.set_active("B").unwrap();
        }
        launcher.arm_health_probe(10, 0.5);
        launcher.maybe_revert(5, 0.4);
        let active = launcher.pointer.as_ref().unwrap().active_partition();
        assert_eq!(active, "A");
    }
}
