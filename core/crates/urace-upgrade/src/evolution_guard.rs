//! Evolution guard — prevents regressions across runtime upgrades.
//!
//! Rust port of `evolution_guard.py`.
//! Records baseline metric snapshots and rejects candidates that regress them.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;
use urace_governance::EscrowRegistry;

#[derive(Debug, Error)]
pub enum EvolutionGuardError {
    #[error("regression in metric '{metric}': baseline={baseline}, candidate={candidate}")]
    Regression {
        metric: String,
        baseline: f64,
        candidate: f64,
    },

    #[error("missing metric '{metric}' in candidate snapshot")]
    MissingMetric { metric: String },

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}

/// Snapshot of numeric metrics for a runtime version.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MetricSnapshot {
    pub metrics: HashMap<String, f64>,
    pub version: String,
}

/// Guards against metric regressions when activating a new runtime.
pub struct EvolutionGuard {
    baseline: MetricSnapshot,
    /// Allowed regression fraction (0.0 = zero tolerance, 0.05 = 5% allowed).
    tolerance: f64,
}

impl EvolutionGuard {
    pub fn new(baseline: MetricSnapshot, tolerance: f64) -> Self {
        EvolutionGuard {
            baseline,
            tolerance,
        }
    }

    /// Checks whether `candidate` regresses any metric beyond `tolerance`.
    pub fn check(&self, candidate: &MetricSnapshot) -> Result<(), EvolutionGuardError> {
        for (metric, &base_val) in &self.baseline.metrics {
            match candidate.metrics.get(metric) {
                None => {
                    return Err(EvolutionGuardError::MissingMetric {
                        metric: metric.clone(),
                    });
                }
                Some(&cand_val) => {
                    // For metrics where higher is better (e.g. throughput), regression = cand < base.
                    // We use: regression if cand < base * (1 - tolerance).
                    let floor = base_val * (1.0 - self.tolerance);
                    if cand_val < floor {
                        return Err(EvolutionGuardError::Regression {
                            metric: metric.clone(),
                            baseline: base_val,
                            candidate: cand_val,
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

// ── M62 — Governance vote gate for runtime upgrades ──────────────────────────

/// Minimum number of governance approvals required to activate a runtime upgrade.
pub const MIN_GOVERNANCE_APPROVALS: usize = 3;

/// A single governance approval for a proposed upgrade.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GovernanceApproval {
    pub approver_id: String,
    pub upgrade_version: String,
    pub approved_at: String,
}

/// Minimum fraction of total vUCR voting power required to approve an upgrade.
pub const MIN_WEIGHTED_APPROVAL_FRACTION: f64 = 0.5;

/// Governance vote registry for upgrade proposals.
///
/// Supports both flat approval counting and vUCR-weighted voting power tallying.
/// When an `EscrowRegistry` is attached, `is_approved_weighted()` uses voting
/// power derived from locked vUCR positions at `current_epoch`.
pub struct GovernanceVoteGate {
    /// upgrade_version → approvals
    approvals: HashMap<String, Vec<GovernanceApproval>>,
    min_approvals: usize,
    /// Optional vUCR escrow registry for weighted governance votes.
    escrow_registry: Option<EscrowRegistry>,
}

impl GovernanceVoteGate {
    pub fn new(min_approvals: usize) -> Self {
        GovernanceVoteGate {
            approvals: HashMap::new(),
            min_approvals,
            escrow_registry: None,
        }
    }

    /// Attach a vUCR escrow registry for token-weighted approval checks.
    pub fn with_escrow_registry(mut self, registry: EscrowRegistry) -> Self {
        self.escrow_registry = Some(registry);
        self
    }

    /// Record an approval. Deduplicates by `approver_id` per version.
    pub fn approve(&mut self, approval: GovernanceApproval) {
        let list = self
            .approvals
            .entry(approval.upgrade_version.clone())
            .or_default();
        if !list.iter().any(|a| a.approver_id == approval.approver_id) {
            list.push(approval);
        }
    }

    /// Returns `true` iff `upgrade_version` has received at least `min_approvals` distinct approvals.
    pub fn is_approved(&self, upgrade_version: &str) -> bool {
        self.approvals
            .get(upgrade_version)
            .map(|a| a.len() >= self.min_approvals)
            .unwrap_or(false)
    }

    /// Total vUCR voting power accumulated for `upgrade_version` at `current_epoch`.
    ///
    /// Each distinct approver contributes their vUCR voting power from the escrow
    /// registry. Returns 0.0 if no escrow registry is attached or no approvals exist.
    pub fn weighted_approval_power(&self, upgrade_version: &str, current_epoch: u64) -> f64 {
        let escrow = match &self.escrow_registry {
            Some(e) => e,
            None => return 0.0,
        };
        self.approvals
            .get(upgrade_version)
            .map(|list| {
                list.iter()
                    .map(|a| escrow.voting_power(&a.approver_id, current_epoch))
                    .sum()
            })
            .unwrap_or(0.0)
    }

    /// Returns `true` iff accumulated voting power for `upgrade_version` meets the
    /// weighted threshold (`>= total_power × MIN_WEIGHTED_APPROVAL_FRACTION`).
    ///
    /// Falls back to flat `is_approved()` when no escrow registry is present.
    pub fn is_approved_weighted(&self, upgrade_version: &str, current_epoch: u64) -> bool {
        let escrow = match &self.escrow_registry {
            Some(e) => e,
            None => return self.is_approved(upgrade_version),
        };
        let total = escrow.total_voting_power(current_epoch);
        if total <= 0.0 {
            return self.is_approved(upgrade_version);
        }
        let accumulated = self.weighted_approval_power(upgrade_version, current_epoch);
        accumulated >= total * MIN_WEIGHTED_APPROVAL_FRACTION
    }

    pub fn approval_count(&self, upgrade_version: &str) -> usize {
        self.approvals
            .get(upgrade_version)
            .map(|a| a.len())
            .unwrap_or(0)
    }

    /// Returns `Ok(())` iff `binary_hash` has sufficient governance approvals.
    pub fn require_approved(&self, binary_hash: &str) -> Result<(), String> {
        if self.is_approved(binary_hash) {
            Ok(())
        } else {
            Err(format!("no governance approval for {binary_hash}"))
        }
    }
}

impl Default for GovernanceVoteGate {
    fn default() -> Self {
        Self::new(MIN_GOVERNANCE_APPROVALS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(pairs: &[(&str, f64)], version: &str) -> MetricSnapshot {
        MetricSnapshot {
            metrics: pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            version: version.to_owned(),
        }
    }

    #[test]
    fn no_regression_passes() {
        let guard = EvolutionGuard::new(snapshot(&[("throughput", 100.0)], "v1"), 0.05);
        assert!(guard
            .check(&snapshot(&[("throughput", 100.0)], "v2"))
            .is_ok());
    }

    #[test]
    fn within_tolerance_passes() {
        let guard = EvolutionGuard::new(snapshot(&[("throughput", 100.0)], "v1"), 0.05);
        assert!(guard
            .check(&snapshot(&[("throughput", 96.0)], "v2"))
            .is_ok());
    }

    #[test]
    fn beyond_tolerance_fails() {
        let guard = EvolutionGuard::new(snapshot(&[("throughput", 100.0)], "v1"), 0.05);
        let err = guard
            .check(&snapshot(&[("throughput", 90.0)], "v2"))
            .unwrap_err();
        assert!(matches!(err, EvolutionGuardError::Regression { .. }));
    }

    #[test]
    fn missing_metric_fails() {
        let guard = EvolutionGuard::new(snapshot(&[("throughput", 100.0)], "v1"), 0.0);
        let err = guard.check(&snapshot(&[], "v2")).unwrap_err();
        assert!(matches!(err, EvolutionGuardError::MissingMetric { .. }));
    }

    // M62 — governance vote gate tests

    #[test]
    fn upgrade_requires_min_approvals() {
        let mut gate = GovernanceVoteGate::new(3);
        assert!(!gate.is_approved("v2.0.0"));

        for i in 0..2u32 {
            gate.approve(GovernanceApproval {
                approver_id: format!("approver-{i}"),
                upgrade_version: "v2.0.0".into(),
                approved_at: "2026-01-01T00:00:00Z".into(),
            });
        }
        assert!(
            !gate.is_approved("v2.0.0"),
            "2 approvals < 3 — not yet approved"
        );

        gate.approve(GovernanceApproval {
            approver_id: "approver-2".into(),
            upgrade_version: "v2.0.0".into(),
            approved_at: "2026-01-01T00:00:00Z".into(),
        });
        assert!(gate.is_approved("v2.0.0"), "3 approvals — approved");
    }

    #[test]
    fn duplicate_approvals_not_counted() {
        let mut gate = GovernanceVoteGate::new(2);
        for _ in 0..5 {
            gate.approve(GovernanceApproval {
                approver_id: "same-approver".into(),
                upgrade_version: "v3.0.0".into(),
                approved_at: "2026-01-01".into(),
            });
        }
        assert_eq!(gate.approval_count("v3.0.0"), 1);
        assert!(!gate.is_approved("v3.0.0"));
    }

    // Weighted approval tests

    #[test]
    fn weighted_approval_uses_escrow_power() {
        use urace_economics::UNIT;
        use urace_governance::{EscrowRegistry, MAX_LOCK_EPOCHS};

        let mut escrow = EscrowRegistry::new();
        // peer-a locks 60 UCR, peer-b locks 40 UCR — total = 100 UCR at epoch 0
        escrow
            .lock("peer-a", 60 * UNIT, MAX_LOCK_EPOCHS, 0)
            .unwrap();
        escrow
            .lock("peer-b", 40 * UNIT, MAX_LOCK_EPOCHS, 0)
            .unwrap();

        let mut gate =
            GovernanceVoteGate::new(MIN_GOVERNANCE_APPROVALS).with_escrow_registry(escrow);

        // peer-a approves: power = 60 UCR → 60/100 = 60% >= 50% threshold
        gate.approve(GovernanceApproval {
            approver_id: "peer-a".into(),
            upgrade_version: "v4.0.0".into(),
            approved_at: "2026-01-01".into(),
        });
        assert!(
            gate.is_approved_weighted("v4.0.0", 0),
            "60% >= 50% — should pass"
        );
    }

    #[test]
    fn weighted_approval_below_threshold_fails() {
        use urace_economics::UNIT;
        use urace_governance::{EscrowRegistry, MAX_LOCK_EPOCHS};

        let mut escrow = EscrowRegistry::new();
        escrow
            .lock("peer-a", 30 * UNIT, MAX_LOCK_EPOCHS, 0)
            .unwrap();
        escrow
            .lock("peer-b", 70 * UNIT, MAX_LOCK_EPOCHS, 0)
            .unwrap();

        let mut gate =
            GovernanceVoteGate::new(MIN_GOVERNANCE_APPROVALS).with_escrow_registry(escrow);

        // only peer-a approves: 30/100 = 30% < 50%
        gate.approve(GovernanceApproval {
            approver_id: "peer-a".into(),
            upgrade_version: "v5.0.0".into(),
            approved_at: "2026-01-01".into(),
        });
        assert!(
            !gate.is_approved_weighted("v5.0.0", 0),
            "30% < 50% — should not pass"
        );
    }

    #[test]
    fn weighted_approval_falls_back_to_flat_without_escrow() {
        let mut gate = GovernanceVoteGate::new(2);
        gate.approve(GovernanceApproval {
            approver_id: "a1".into(),
            upgrade_version: "v6.0.0".into(),
            approved_at: "2026-01-01".into(),
        });
        gate.approve(GovernanceApproval {
            approver_id: "a2".into(),
            upgrade_version: "v6.0.0".into(),
            approved_at: "2026-01-01".into(),
        });
        // No escrow — falls back to flat count (2 >= 2)
        assert!(gate.is_approved_weighted("v6.0.0", 0));
    }
}
