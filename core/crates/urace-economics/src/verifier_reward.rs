//! H9 — VerifierRewardLedger with rail-isolated incentives.
//!
//! Verifiers (actors that grade a feature's evidence tier) earn an
//! incentive when their grade survives the dispute window AND a
//! downstream consumer agrees. The reward *type* is scope-pinned:
//!
//!   - `EconomyScope::Required` (paid rail): UCR-denominated payout,
//!     funded by a Required reward budget. Verifiers must post
//!     collateral (`ScopeCollateralRegistry::Required`) and a wrong
//!     grade slashes it.
//!
//!   - `EconomyScope::MetaOnly` (free rail): rep-meta credit only, no
//!     UCR. Wrong grade triggers rep-meta decay (caller applies via
//!     `ConsumptionRepLedger`); no collateral exists to slash.
//!
//! The ledger composes four existing guards:
//!
//!   1. G5 self-verify ban — `check_contributor_not_verifier` in
//!      `duties.rs`.
//!   2. E9 collusion graph — scoped per `EconomyScope` by H10
//!      (`ScopedCollusionGraph`).
//!   3. H11 composed cartel+sybil detector — denies reward and marks
//!      the record `Denied` when both axes cross.
//!   4. Dispute window — payouts mature only after N epochs with no
//!      overturn; `mature_payout` enforces it.
//!
//! Pure-policy: no settlement I/O. Caller owns the actual stake
//! transfer and rep-meta decay once this module returns a decision.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_config::CollusionWeights;
use urace_types::EconomyScope;

use crate::composed_vector::{
    composed_cartel_check, ComposedPolicy, ComposedVectorConfig, ComposedVectorError,
};
use crate::duties::{check_contributor_not_verifier, DutiesError};
use crate::executor_attribution::EvidenceGradeTag;
use crate::scope_policy::apply_slash_rate;
use crate::scoped_cartel::{CollateralError, ScopeCollateralRegistry, ScopedCollusionGraph};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerifierGradeRecord {
    pub verifier_id: String,
    pub feature_hash: String,
    pub contributor_id: String,
    pub asserted_grade: EvidenceGradeTag,
    pub scope: EconomyScope,
    pub epoch_recorded: u64,
    /// Required-rail stake (UCR base units). Always 0 on MetaOnly.
    pub staked_units: u64,
    pub status: GradeStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum GradeStatus {
    Pending,
    Matured {
        paid_units: u64,
        paid_rep_meta: u64,
    },
    Denied {
        reason: DenyReason,
    },
    Slashed {
        slashed_units: u64,
        actual_grade: EvidenceGradeTag,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DenyReason {
    ComposedCartel {
        scope: EconomyScope,
        max_weight: f64,
    },
    DisputeOverturned,
    ConsumptionRepDisagrees,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifierRewardConfig {
    pub dispute_window_epochs: u64,
    /// UCR payout per Required-rail accepted grade.
    pub required_reward_units: u64,
    /// Rep-meta credit per MetaOnly accepted grade.
    pub meta_reward_rep: u64,
    /// Minimum Required-rail stake for a verifier.
    pub min_required_stake_units: u64,
    pub composed: ComposedVectorConfig,
}

impl Default for VerifierRewardConfig {
    fn default() -> Self {
        Self {
            dispute_window_epochs: 3,
            required_reward_units: 100_000, // 0.001 UCR
            meta_reward_rep: 1,
            min_required_stake_units: 1_000_000, // 0.01 UCR
            composed: ComposedVectorConfig::default(),
        }
    }
}

impl VerifierRewardConfig {
    /// For MetaOnly records we need an AnyScope composed check — the
    /// composed vector is a cross-rail signal, so MetaOnly verifiers
    /// can still be denied if they appear in Required cartels.
    fn composed_for(&self, scope: EconomyScope) -> ComposedVectorConfig {
        let mut c = self.composed.clone();
        c.policy = match scope {
            EconomyScope::Required => ComposedPolicy::SameScope(EconomyScope::Required),
            EconomyScope::MetaOnly => ComposedPolicy::AnyScope,
        };
        c
    }
}

#[derive(Debug, Error, PartialEq)]
pub enum VerifierRewardError {
    #[error("empty verifier_id")]
    EmptyVerifierId,
    #[error("empty feature_hash")]
    EmptyFeatureHash,
    #[error("self-verification: verifier `{0}` is also the contributor")]
    SelfVerification(String),
    #[error(
        "composed cartel+sybil finding for `{verifier_id}` in `{scope:?}` (weight {max_weight})"
    )]
    ComposedCartelFound {
        verifier_id: String,
        scope: EconomyScope,
        max_weight: f64,
    },
    #[error("duplicate grade from verifier `{verifier_id}` for feature `{feature_hash}`")]
    DuplicateGrade {
        verifier_id: String,
        feature_hash: String,
    },
    #[error("record not found")]
    RecordNotFound,
    #[error("dispute window still open; current_epoch={current} < mature_at={mature_at}")]
    DisputeWindowOpen { current: u64, mature_at: u64 },
    #[error("downstream consumption rep disagrees with grade")]
    ConsumptionRepDisagrees,
    #[error("insufficient required-rail stake: have {have}, need {need}")]
    InsufficientStake { have: u64, need: u64 },
    #[error("duties error: {0:?}")]
    Duties(DutiesError),
    #[error("composed detector error: {0:?}")]
    Composed(ComposedVectorError),
    #[error("collateral error: {0:?}")]
    Collateral(CollateralError),
    #[error("record already matured/slashed")]
    RecordFinalized,
    #[error("MetaOnly record cannot be slashed in UCR")]
    MetaOnlySlashRefused,
}

/// H13 — Produce an `AuditEvent` describing a composed cartel denial.
///
/// Pure helper: callers append the returned event to whichever audit sink
/// they maintain. Keeps `urace-economics` free of any ledger-engine dep
/// while still giving `record_grade` consumers a canonical audit record
/// for the denial path.
pub fn composed_cartel_denial_event(
    verifier_id: &str,
    scope: EconomyScope,
    max_weight: f64,
) -> urace_audit_types::AuditEvent {
    let details = serde_json::json!({
        "reason": "composed_cartel",
        "scope": scope,
        "max_pairwise_weight": max_weight,
    });
    urace_audit_types::AuditEvent::new(
        urace_audit_types::AuditKind::VerifierGradeDenied,
        verifier_id,
        details,
    )
    .with_target(verifier_id)
    .with_scope(scope)
}

/// H17 — Produce an `AuditEvent` describing a Required-rail stake seizure
/// under H12 `slash_rate_bps`.
///
/// Pure helper: `slash_wrong_grade` returns the seized unit count; the
/// caller feeds that plus the actual (correct) grade in here and appends
/// the event to whichever audit sink it maintains. Scope is pinned to
/// `Required` because MetaOnly never enters this path.
pub fn verifier_slashed_event(
    verifier_id: &str,
    seized_units: u64,
    actual_grade: EvidenceGradeTag,
) -> urace_audit_types::AuditEvent {
    let details = serde_json::json!({
        "reason": "wrong_grade",
        "scope": EconomyScope::Required,
        "seized_units": seized_units,
        "actual_grade": actual_grade,
    });
    urace_audit_types::AuditEvent::new(
        urace_audit_types::AuditKind::VerifierSlashed,
        verifier_id,
        details,
    )
    .with_target(verifier_id)
    .with_scope(EconomyScope::Required)
}

impl From<DutiesError> for VerifierRewardError {
    fn from(d: DutiesError) -> Self {
        Self::Duties(d)
    }
}

impl From<ComposedVectorError> for VerifierRewardError {
    fn from(c: ComposedVectorError) -> Self {
        Self::Composed(c)
    }
}

impl From<CollateralError> for VerifierRewardError {
    fn from(c: CollateralError) -> Self {
        Self::Collateral(c)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PayoutDecision {
    /// Required-rail: `units` to be transferred from reward pool to verifier.
    PayUcr { units: u64 },
    /// MetaOnly-rail: `rep_meta` to be credited to verifier.
    PayRepMeta { rep_meta: u64 },
    /// Already denied or finalized — no further action.
    NothingDue,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct VerifierRewardLedger {
    #[serde(with = "records_serde")]
    records: BTreeMap<(String, String), VerifierGradeRecord>,
}

mod records_serde {
    use super::{BTreeMap, VerifierGradeRecord};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(
        m: &BTreeMap<(String, String), VerifierGradeRecord>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let v: Vec<&VerifierGradeRecord> = m.values().collect();
        v.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<BTreeMap<(String, String), VerifierGradeRecord>, D::Error> {
        let v: Vec<VerifierGradeRecord> = Vec::deserialize(d)?;
        Ok(v.into_iter()
            .map(|r| ((r.verifier_id.clone(), r.feature_hash.clone()), r))
            .collect())
    }
}

impl VerifierRewardLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a verifier's asserted grade. Enforces the four guards up
    /// front; a passing call means the record is admitted but not yet
    /// paid (status `Pending`).
    #[allow(clippy::too_many_arguments)]
    pub fn record_grade(
        &mut self,
        verifier_id: &str,
        feature_hash: &str,
        contributor_id: &str,
        asserted_grade: EvidenceGradeTag,
        scope: EconomyScope,
        epoch: u64,
        collateral: &ScopeCollateralRegistry,
        graphs: &ScopedCollusionGraph,
        sybil_count: usize,
        weights: &CollusionWeights,
        cfg: &VerifierRewardConfig,
    ) -> Result<(), VerifierRewardError> {
        if verifier_id.is_empty() {
            return Err(VerifierRewardError::EmptyVerifierId);
        }
        if feature_hash.is_empty() {
            return Err(VerifierRewardError::EmptyFeatureHash);
        }
        check_contributor_not_verifier(contributor_id, verifier_id)?;

        // Required-rail: verify stake coverage before admission.
        let staked = match scope {
            EconomyScope::Required => {
                let bal = collateral.balance(verifier_id, scope);
                if bal < cfg.min_required_stake_units {
                    return Err(VerifierRewardError::InsufficientStake {
                        have: bal,
                        need: cfg.min_required_stake_units,
                    });
                }
                cfg.min_required_stake_units
            }
            EconomyScope::MetaOnly => 0,
        };

        // Composed cartel+sybil check: deny up front rather than admit
        // a record we'll have to unwind.
        let composed_cfg = cfg.composed_for(scope);
        if let Some(finding) =
            composed_cartel_check(verifier_id, graphs, sybil_count, weights, &composed_cfg)?
        {
            return Err(VerifierRewardError::ComposedCartelFound {
                verifier_id: verifier_id.to_owned(),
                scope: finding.cartel_scope,
                max_weight: finding.max_pairwise_weight,
            });
        }

        let key = (verifier_id.to_owned(), feature_hash.to_owned());
        if self.records.contains_key(&key) {
            return Err(VerifierRewardError::DuplicateGrade {
                verifier_id: verifier_id.to_owned(),
                feature_hash: feature_hash.to_owned(),
            });
        }
        self.records.insert(
            key,
            VerifierGradeRecord {
                verifier_id: verifier_id.to_owned(),
                feature_hash: feature_hash.to_owned(),
                contributor_id: contributor_id.to_owned(),
                asserted_grade,
                scope,
                epoch_recorded: epoch,
                staked_units: staked,
                status: GradeStatus::Pending,
            },
        );
        Ok(())
    }

    pub fn get(&self, verifier_id: &str, feature_hash: &str) -> Option<&VerifierGradeRecord> {
        self.records
            .get(&(verifier_id.to_owned(), feature_hash.to_owned()))
    }

    /// Mature a `Pending` record into a payout. Requires:
    ///   - `current_epoch ≥ epoch_recorded + cfg.dispute_window_epochs`
    ///   - `downstream_agrees == true` (downstream consumption-rep concurs)
    pub fn mature_payout(
        &mut self,
        verifier_id: &str,
        feature_hash: &str,
        current_epoch: u64,
        downstream_agrees: bool,
        cfg: &VerifierRewardConfig,
    ) -> Result<PayoutDecision, VerifierRewardError> {
        let key = (verifier_id.to_owned(), feature_hash.to_owned());
        let rec = self
            .records
            .get_mut(&key)
            .ok_or(VerifierRewardError::RecordNotFound)?;
        match &rec.status {
            GradeStatus::Matured { .. } | GradeStatus::Slashed { .. } => {
                return Err(VerifierRewardError::RecordFinalized);
            }
            GradeStatus::Denied { .. } => {
                return Ok(PayoutDecision::NothingDue);
            }
            GradeStatus::Pending => {}
        }
        let mature_at = rec.epoch_recorded + cfg.dispute_window_epochs;
        if current_epoch < mature_at {
            return Err(VerifierRewardError::DisputeWindowOpen {
                current: current_epoch,
                mature_at,
            });
        }
        if !downstream_agrees {
            rec.status = GradeStatus::Denied {
                reason: DenyReason::ConsumptionRepDisagrees,
            };
            return Err(VerifierRewardError::ConsumptionRepDisagrees);
        }
        let (decision, status) = match rec.scope {
            EconomyScope::Required => (
                PayoutDecision::PayUcr {
                    units: cfg.required_reward_units,
                },
                GradeStatus::Matured {
                    paid_units: cfg.required_reward_units,
                    paid_rep_meta: 0,
                },
            ),
            EconomyScope::MetaOnly => (
                PayoutDecision::PayRepMeta {
                    rep_meta: cfg.meta_reward_rep,
                },
                GradeStatus::Matured {
                    paid_units: 0,
                    paid_rep_meta: cfg.meta_reward_rep,
                },
            ),
        };
        rec.status = status;
        Ok(decision)
    }

    /// Slash a verifier that was shown to assert a wrong grade. On
    /// Required: deducts up to `staked_units` from the Required
    /// collateral registry. On MetaOnly: refused — free-rail penalty
    /// is rep-meta decay, applied by the caller via
    /// `ConsumptionRepLedger`, not here.
    pub fn slash_wrong_grade(
        &mut self,
        verifier_id: &str,
        feature_hash: &str,
        actual_grade: EvidenceGradeTag,
        collateral: &mut ScopeCollateralRegistry,
    ) -> Result<u64, VerifierRewardError> {
        let key = (verifier_id.to_owned(), feature_hash.to_owned());
        let rec = self
            .records
            .get_mut(&key)
            .ok_or(VerifierRewardError::RecordNotFound)?;
        match &rec.status {
            GradeStatus::Slashed { .. } | GradeStatus::Matured { .. } => {
                return Err(VerifierRewardError::RecordFinalized);
            }
            _ => {}
        }
        if rec.asserted_grade == actual_grade {
            // Not actually wrong — nothing to slash.
            return Ok(0);
        }
        match rec.scope {
            EconomyScope::MetaOnly => Err(VerifierRewardError::MetaOnlySlashRefused),
            EconomyScope::Required => {
                // H16: apply H12 slash_rate_bps to the staked bond so the
                // policy table binds the effective seizure amount.
                let seize = apply_slash_rate(EconomyScope::Required, rec.staked_units);
                let took = collateral.slash(&rec.verifier_id, EconomyScope::Required, seize)?;
                rec.status = GradeStatus::Slashed {
                    slashed_units: took,
                    actual_grade,
                };
                Ok(took)
            }
        }
    }

    /// Count records by status (metrics / audit).
    pub fn count_by_status(&self) -> (usize, usize, usize, usize) {
        let mut pending = 0;
        let mut matured = 0;
        let mut denied = 0;
        let mut slashed = 0;
        for r in self.records.values() {
            match r.status {
                GradeStatus::Pending => pending += 1,
                GradeStatus::Matured { .. } => matured += 1,
                GradeStatus::Denied { .. } => denied += 1,
                GradeStatus::Slashed { .. } => slashed += 1,
            }
        }
        (pending, matured, denied, slashed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collusion_graph::CollusionSignal;

    fn w() -> CollusionWeights {
        CollusionWeights::default()
    }

    fn cfg() -> VerifierRewardConfig {
        VerifierRewardConfig::default()
    }

    fn staked_required(verifier: &str, amount: u64) -> ScopeCollateralRegistry {
        let mut r = ScopeCollateralRegistry::new();
        r.deposit(verifier, EconomyScope::Required, amount).unwrap();
        r
    }

    #[test]
    fn h9_required_record_pending_then_matures() {
        let coll = staked_required("v1", 1_000_000);
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "contributor-x",
            EvidenceGradeTag::E2,
            EconomyScope::Required,
            5,
            &coll,
            &graphs,
            0,
            &w(),
            &cfg(),
        )
        .unwrap();
        // Dispute window = 3; epoch 5 → mature at 8.
        let err = led
            .mature_payout("v1", "feat-a", 7, true, &cfg())
            .unwrap_err();
        assert!(matches!(err, VerifierRewardError::DisputeWindowOpen { .. }));
        let payout = led.mature_payout("v1", "feat-a", 8, true, &cfg()).unwrap();
        assert_eq!(payout, PayoutDecision::PayUcr { units: 100_000 });
    }

    #[test]
    fn h9_meta_record_pays_rep_meta_not_ucr() {
        let coll = ScopeCollateralRegistry::new();
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "contributor-x",
            EvidenceGradeTag::E2,
            EconomyScope::MetaOnly,
            0,
            &coll,
            &graphs,
            0,
            &w(),
            &cfg(),
        )
        .unwrap();
        let payout = led.mature_payout("v1", "feat-a", 3, true, &cfg()).unwrap();
        assert_eq!(payout, PayoutDecision::PayRepMeta { rep_meta: 1 });
    }

    #[test]
    fn h9_self_verification_rejected() {
        let coll = staked_required("alice", 1_000_000);
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        let err = led
            .record_grade(
                "alice",
                "feat-a",
                "alice",
                EvidenceGradeTag::E2,
                EconomyScope::Required,
                0,
                &coll,
                &graphs,
                0,
                &w(),
                &cfg(),
            )
            .unwrap_err();
        assert!(matches!(
            err,
            VerifierRewardError::Duties(DutiesError::SelfVerification { .. })
        ));
    }

    #[test]
    fn h9_insufficient_required_stake_rejected() {
        let coll = ScopeCollateralRegistry::new();
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        let err = led
            .record_grade(
                "v1",
                "feat-a",
                "contributor-x",
                EvidenceGradeTag::E2,
                EconomyScope::Required,
                0,
                &coll,
                &graphs,
                0,
                &w(),
                &cfg(),
            )
            .unwrap_err();
        assert!(matches!(err, VerifierRewardError::InsufficientStake { .. }));
    }

    #[test]
    fn h9_meta_requires_no_stake() {
        let coll = ScopeCollateralRegistry::new();
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "contributor-x",
            EvidenceGradeTag::E2,
            EconomyScope::MetaOnly,
            0,
            &coll,
            &graphs,
            0,
            &w(),
            &cfg(),
        )
        .unwrap();
        assert!(led.get("v1", "feat-a").is_some());
    }

    #[test]
    fn h9_composed_cartel_denies_required_record() {
        // Verifier v1 has 3 sybils AND strong cartel edge in Required.
        let coll = staked_required("v1", 1_000_000);
        let mut graphs = ScopedCollusionGraph::new();
        graphs
            .record_signal(
                EconomyScope::Required,
                "v1",
                "v2",
                CollusionSignal::SharedCustody,
                &w(),
            )
            .unwrap();
        let mut led = VerifierRewardLedger::new();
        let err = led
            .record_grade(
                "v1",
                "feat-a",
                "contributor-x",
                EvidenceGradeTag::E2,
                EconomyScope::Required,
                0,
                &coll,
                &graphs,
                3,
                &w(),
                &cfg(),
            )
            .unwrap_err();
        assert!(matches!(
            err,
            VerifierRewardError::ComposedCartelFound { .. }
        ));
    }

    #[test]
    fn h9_composed_cartel_denies_meta_via_anyscope() {
        // MetaOnly verifier with a Required-rail cartel edge gets denied
        // because MetaOnly policy is AnyScope.
        let coll = ScopeCollateralRegistry::new();
        let mut graphs = ScopedCollusionGraph::new();
        graphs
            .record_signal(
                EconomyScope::Required,
                "v1",
                "v2",
                CollusionSignal::SharedCustody,
                &w(),
            )
            .unwrap();
        let mut led = VerifierRewardLedger::new();
        let err = led
            .record_grade(
                "v1",
                "feat-a",
                "contributor-x",
                EvidenceGradeTag::E2,
                EconomyScope::MetaOnly,
                0,
                &coll,
                &graphs,
                3,
                &w(),
                &cfg(),
            )
            .unwrap_err();
        assert!(matches!(
            err,
            VerifierRewardError::ComposedCartelFound { .. }
        ));
    }

    #[test]
    fn h9_single_axis_does_not_deny() {
        // Only sybil count (no cartel) → admitted.
        let coll = staked_required("v1", 1_000_000);
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "contributor-x",
            EvidenceGradeTag::E2,
            EconomyScope::Required,
            0,
            &coll,
            &graphs,
            10,
            &w(),
            &cfg(),
        )
        .unwrap();
        assert!(led.get("v1", "feat-a").is_some());
    }

    #[test]
    fn h9_duplicate_grade_rejected() {
        let coll = staked_required("v1", 1_000_000);
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "c",
            EvidenceGradeTag::E2,
            EconomyScope::Required,
            0,
            &coll,
            &graphs,
            0,
            &w(),
            &cfg(),
        )
        .unwrap();
        let err = led
            .record_grade(
                "v1",
                "feat-a",
                "c",
                EvidenceGradeTag::E3,
                EconomyScope::Required,
                1,
                &coll,
                &graphs,
                0,
                &w(),
                &cfg(),
            )
            .unwrap_err();
        assert!(matches!(err, VerifierRewardError::DuplicateGrade { .. }));
    }

    #[test]
    fn h9_downstream_disagree_marks_denied() {
        let coll = staked_required("v1", 1_000_000);
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "c",
            EvidenceGradeTag::E2,
            EconomyScope::Required,
            0,
            &coll,
            &graphs,
            0,
            &w(),
            &cfg(),
        )
        .unwrap();
        let err = led
            .mature_payout("v1", "feat-a", 3, false, &cfg())
            .unwrap_err();
        assert!(matches!(err, VerifierRewardError::ConsumptionRepDisagrees));
        match &led.get("v1", "feat-a").unwrap().status {
            GradeStatus::Denied { reason } => {
                assert_eq!(reason, &DenyReason::ConsumptionRepDisagrees);
            }
            s => panic!("expected Denied, got {:?}", s),
        }
    }

    #[test]
    fn h9_slash_required_deducts_stake() {
        let mut coll = staked_required("v1", 2_000_000);
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "c",
            EvidenceGradeTag::E3,
            EconomyScope::Required,
            0,
            &coll,
            &graphs,
            0,
            &w(),
            &cfg(),
        )
        .unwrap();
        let took = led
            .slash_wrong_grade(
                "v1",
                "feat-a",
                EvidenceGradeTag::E1, // actual grade differs from asserted
                &mut coll,
            )
            .unwrap();
        // H16: seize = apply_slash_rate(Required, 1_000_000) = 500_000.
        assert_eq!(took, 500_000);
        assert_eq!(coll.balance("v1", EconomyScope::Required), 1_500_000);
    }

    #[test]
    fn h9_slash_meta_refused() {
        let mut coll = ScopeCollateralRegistry::new();
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "c",
            EvidenceGradeTag::E3,
            EconomyScope::MetaOnly,
            0,
            &coll,
            &graphs,
            0,
            &w(),
            &cfg(),
        )
        .unwrap();
        let err = led
            .slash_wrong_grade("v1", "feat-a", EvidenceGradeTag::E1, &mut coll)
            .unwrap_err();
        assert!(matches!(err, VerifierRewardError::MetaOnlySlashRefused));
    }

    #[test]
    fn h9_slash_noop_when_grade_matches_actual() {
        let mut coll = staked_required("v1", 2_000_000);
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "c",
            EvidenceGradeTag::E2,
            EconomyScope::Required,
            0,
            &coll,
            &graphs,
            0,
            &w(),
            &cfg(),
        )
        .unwrap();
        let took = led
            .slash_wrong_grade("v1", "feat-a", EvidenceGradeTag::E2, &mut coll)
            .unwrap();
        assert_eq!(took, 0);
    }

    #[test]
    fn h9_matured_cannot_be_slashed() {
        let mut coll = staked_required("v1", 2_000_000);
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "c",
            EvidenceGradeTag::E2,
            EconomyScope::Required,
            0,
            &coll,
            &graphs,
            0,
            &w(),
            &cfg(),
        )
        .unwrap();
        led.mature_payout("v1", "feat-a", 3, true, &cfg()).unwrap();
        let err = led
            .slash_wrong_grade("v1", "feat-a", EvidenceGradeTag::E1, &mut coll)
            .unwrap_err();
        assert!(matches!(err, VerifierRewardError::RecordFinalized));
    }

    #[test]
    fn h9_empty_verifier_rejected() {
        let coll = ScopeCollateralRegistry::new();
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        let err = led
            .record_grade(
                "",
                "feat-a",
                "c",
                EvidenceGradeTag::E2,
                EconomyScope::MetaOnly,
                0,
                &coll,
                &graphs,
                0,
                &w(),
                &cfg(),
            )
            .unwrap_err();
        assert_eq!(err, VerifierRewardError::EmptyVerifierId);
    }

    #[test]
    fn h9_empty_feature_hash_rejected() {
        let coll = ScopeCollateralRegistry::new();
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        let err = led
            .record_grade(
                "v1",
                "",
                "c",
                EvidenceGradeTag::E2,
                EconomyScope::MetaOnly,
                0,
                &coll,
                &graphs,
                0,
                &w(),
                &cfg(),
            )
            .unwrap_err();
        assert_eq!(err, VerifierRewardError::EmptyFeatureHash);
    }

    #[test]
    fn h9_count_by_status_tracks_lifecycle() {
        let mut coll = staked_required("v1", 2_000_000);
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "c",
            EvidenceGradeTag::E2,
            EconomyScope::Required,
            0,
            &coll,
            &graphs,
            0,
            &w(),
            &cfg(),
        )
        .unwrap();
        assert_eq!(led.count_by_status(), (1, 0, 0, 0));
        led.mature_payout("v1", "feat-a", 3, true, &cfg()).unwrap();
        assert_eq!(led.count_by_status(), (0, 1, 0, 0));
        let _ = led.slash_wrong_grade("v1", "feat-a", EvidenceGradeTag::E1, &mut coll);
        // Matured cannot be slashed; counts unchanged.
        assert_eq!(led.count_by_status(), (0, 1, 0, 0));
    }

    #[test]
    fn h9_serde_roundtrip() {
        let coll = staked_required("v1", 1_000_000);
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "c",
            EvidenceGradeTag::E2,
            EconomyScope::Required,
            0,
            &coll,
            &graphs,
            0,
            &w(),
            &cfg(),
        )
        .unwrap();
        let j = serde_json::to_string(&led).unwrap();
        let back: VerifierRewardLedger = serde_json::from_str(&j).unwrap();
        assert_eq!(back.count_by_status(), led.count_by_status());
    }

    #[test]
    fn h16_slash_rate_bps_binds_required_seizure() {
        let mut coll = staked_required("v1", 10_000_000);
        let graphs = ScopedCollusionGraph::new();
        let mut led = VerifierRewardLedger::new();
        led.record_grade(
            "v1",
            "feat-a",
            "c",
            EvidenceGradeTag::E3,
            EconomyScope::Required,
            0,
            &coll,
            &graphs,
            0,
            &w(),
            &cfg(),
        )
        .unwrap();
        let took = led
            .slash_wrong_grade("v1", "feat-a", EvidenceGradeTag::E1, &mut coll)
            .unwrap();
        // staked_units = cfg().min_required_stake_units = 1_000_000;
        // H12 Required = 5_000 bps = 50%  →  seize = 500_000.
        assert_eq!(took, 500_000);
        assert_eq!(coll.balance("v1", EconomyScope::Required), 9_500_000);
    }

    #[test]
    fn h13_composed_cartel_denial_event_shape() {
        let ev = composed_cartel_denial_event("v1", EconomyScope::Required, 0.82);
        assert!(matches!(
            ev.kind,
            urace_audit_types::AuditKind::VerifierGradeDenied
        ));
        assert_eq!(ev.actor, "v1");
        assert_eq!(ev.target.as_deref(), Some("v1"));
        assert_eq!(ev.economy_scope, Some(EconomyScope::Required));
        assert_eq!(
            ev.details.get("reason").and_then(|v| v.as_str()),
            Some("composed_cartel")
        );
    }

    #[test]
    fn h17_verifier_slashed_event_shape() {
        let ev = verifier_slashed_event("v1", 500_000, EvidenceGradeTag::E2);
        assert!(matches!(
            ev.kind,
            urace_audit_types::AuditKind::VerifierSlashed
        ));
        assert_eq!(ev.actor, "v1");
        assert_eq!(ev.target.as_deref(), Some("v1"));
        assert_eq!(ev.economy_scope, Some(EconomyScope::Required));
        assert_eq!(
            ev.details.get("reason").and_then(|v| v.as_str()),
            Some("wrong_grade")
        );
        assert_eq!(
            ev.details.get("seized_units").and_then(|v| v.as_u64()),
            Some(500_000)
        );
    }
}
