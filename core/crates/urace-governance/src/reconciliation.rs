//! ReconciliationEngine — Step 4 of URACE Phase 2.
//!
//! Resolves whether an executor result should be accepted by running 7
//! sequential checks. First failure short-circuits — the engine never
//! partially accepts.
//!
//! Stage order is fixed: Baseline → Authority → Artifact → Evidence →
//! Intent → Resource → Acceptance.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use thiserror::Error;
use urace_qualification::evidence_admissibility::{EvidenceAdmissibilityPipeline, EvidenceRecord};
use urace_qualification::quality_scorer::{QualityScorer, QualityScoringInput};
use urace_state::accepted_state::AcceptedProductState;

// ── ReconciliationStage ───────────────────────────────────────────────────────

/// The 7 sequential stages run by `ReconciliationEngine::reconcile()`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReconciliationStage {
    /// Stage 1: baseline_commit_hash matches AcceptedProductState.
    Baseline,
    /// Stage 2: authority grant still valid, not expired.
    Authority,
    /// Stage 3: artifact hash is non-empty (structural check; full merge in Phase 4).
    Artifact,
    /// Stage 4: evidence admissibility — no executor-claim-only sets.
    Evidence,
    /// Stage 5: claimed_intent_revision matches active_intent_revision.
    Intent,
    /// Stage 6: actual_cost_usd <= reserved_budget_usd (Decimal comparison).
    Resource,
    /// Stage 7: quality_score >= quality_floor.
    Acceptance,
}

/// Pre-validation result for pool-backing invariant on governance proposals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackingValidationResult {
    /// Proposal does not violate pool backing.
    Ok,
    /// Proposal would cause pool underfunding — rejected.
    BackingInvariantBreach {
        /// Requested reward increase in UCR base units.
        requested_increase: u64,
        /// Current available backing capacity in UCR base units.
        available_capacity: u64,
    },
}

// ── ReconciliationInput ───────────────────────────────────────────────────────

/// All fields required to run the 7-stage reconciliation check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconciliationInput {
    pub work_id: String,
    pub baseline_commit_hash: String,
    pub authority_grant_id: String,
    pub authority_grant_expires_secs: u64,
    pub artifact_hash: String,
    pub evidence_records: Vec<EvidenceRecord>,
    pub active_intent_revision: String,
    pub claimed_intent_revision: String,
    /// Exact decimal — never f64 for budget arithmetic.
    pub reserved_budget_usd: Decimal,
    pub actual_cost_usd: Decimal,
    pub quality_score: f64,
}

// ── ReconciliationVerdict ─────────────────────────────────────────────────────

/// The outcome of `ReconciliationEngine::reconcile()`.
///
/// Business-rule failures produce `Ok(Rejected)`; `Err` is reserved for
/// unexpected internal failures.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ReconciliationVerdict {
    Accepted,
    Rejected {
        stage: ReconciliationStage,
        reason: String,
    },
}

// ── ReconciliationError ───────────────────────────────────────────────────────

#[derive(Debug, Error)]
pub enum ReconciliationError {
    #[error("stale baseline: expected {expected}, got {got}")]
    StaleBaseline { expected: String, got: String },

    #[error("authority grant expired at {expired_secs}")]
    AuthorityExpired { expired_secs: u64 },

    #[error("empty artifact hash")]
    EmptyArtifactHash,

    #[error("evidence inadmissible: {0}")]
    EvidenceInadmissible(String),

    #[error("intent revision mismatch: active {active}, claimed {claimed}")]
    IntentMismatch { active: String, claimed: String },

    #[error("budget overrun: reserved {reserved}, actual {actual}")]
    BudgetOverrun { reserved: String, actual: String },

    #[error("quality gate failed: score {score:.4} < floor {floor:.4}")]
    QualityGateFailed { score: f64, floor: f64 },
}

// ── ReconciliationEngine ──────────────────────────────────────────────────────

pub struct ReconciliationEngine {
    // Retained for Phase 4 per-record `assess()` calls; Stage 4 currently uses
    // the static `strongest_source` path.
    #[allow(dead_code)]
    admissibility: EvidenceAdmissibilityPipeline,
    quality_floor: f64,
    quality_scorer: Option<Arc<dyn QualityScorer>>,
}

impl ReconciliationEngine {
    pub fn new(quality_floor: f64) -> Self {
        Self {
            admissibility: EvidenceAdmissibilityPipeline::new(),
            quality_floor,
            quality_scorer: None,
        }
    }

    /// Build an engine with an optional quality scorer injected for stage 7.
    pub fn with_scorer(quality_floor: f64, scorer: Arc<dyn QualityScorer>) -> Self {
        Self {
            admissibility: EvidenceAdmissibilityPipeline::new(),
            quality_floor,
            quality_scorer: Some(scorer),
        }
    }

    /// Run all 7 stages in sequential order. First failure short-circuits.
    ///
    /// Returns `Ok(ReconciliationVerdict)` on completion (Accepted or Rejected).
    /// Only returns `Err` for unexpected internal failures (should be rare).
    pub fn reconcile(
        &self,
        input: &ReconciliationInput,
        accepted_state: &AcceptedProductState,
        now_secs: u64,
    ) -> Result<ReconciliationVerdict, ReconciliationError> {
        if let Err(e) = self.check_baseline(input, accepted_state) {
            return Ok(ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Baseline,
                reason: e.to_string(),
            });
        }

        if let Err(e) = self.check_authority(input, now_secs) {
            return Ok(ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Authority,
                reason: e.to_string(),
            });
        }

        if let Err(e) = self.check_artifact(input) {
            return Ok(ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Artifact,
                reason: e.to_string(),
            });
        }

        if let Err(e) = self.check_evidence(input) {
            return Ok(ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Evidence,
                reason: e.to_string(),
            });
        }

        if let Err(e) = self.check_intent(input) {
            return Ok(ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Intent,
                reason: e.to_string(),
            });
        }

        if let Err(e) = self.check_resource(input) {
            return Ok(ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Resource,
                reason: e.to_string(),
            });
        }

        if let Err(e) = self.check_acceptance(input) {
            return Ok(ReconciliationVerdict::Rejected {
                stage: ReconciliationStage::Acceptance,
                reason: e.to_string(),
            });
        }

        Ok(ReconciliationVerdict::Accepted)
    }

    // ── Stage implementations ─────────────────────────────────────────────────

    /// Stage 1: baseline_commit_hash must match AcceptedProductState.
    fn check_baseline(
        &self,
        input: &ReconciliationInput,
        state: &AcceptedProductState,
    ) -> Result<(), ReconciliationError> {
        if input.baseline_commit_hash != state.baseline_commit_hash {
            return Err(ReconciliationError::StaleBaseline {
                expected: state.baseline_commit_hash.clone(),
                got: input.baseline_commit_hash.clone(),
            });
        }
        Ok(())
    }

    /// Stage 2: authority grant must not be expired.
    fn check_authority(
        &self,
        input: &ReconciliationInput,
        now_secs: u64,
    ) -> Result<(), ReconciliationError> {
        if now_secs >= input.authority_grant_expires_secs {
            return Err(ReconciliationError::AuthorityExpired {
                expired_secs: input.authority_grant_expires_secs,
            });
        }
        Ok(())
    }

    /// Stage 3: artifact hash must be non-empty. Full merge check is Phase 4.
    fn check_artifact(&self, input: &ReconciliationInput) -> Result<(), ReconciliationError> {
        if input.artifact_hash.is_empty() {
            return Err(ReconciliationError::EmptyArtifactHash);
        }
        Ok(())
    }

    /// Stage 4: evidence set must contain at least one non-ExecutorClaim record.
    fn check_evidence(&self, input: &ReconciliationInput) -> Result<(), ReconciliationError> {
        EvidenceAdmissibilityPipeline::strongest_source(&input.evidence_records)
            .map_err(|e| ReconciliationError::EvidenceInadmissible(e.to_string()))?;
        Ok(())
    }

    /// Stage 5: claimed_intent_revision must match active_intent_revision.
    fn check_intent(&self, input: &ReconciliationInput) -> Result<(), ReconciliationError> {
        if input.claimed_intent_revision != input.active_intent_revision {
            return Err(ReconciliationError::IntentMismatch {
                active: input.active_intent_revision.clone(),
                claimed: input.claimed_intent_revision.clone(),
            });
        }
        Ok(())
    }

    /// Stage 6: actual_cost_usd must not exceed reserved_budget_usd.
    ///
    /// Uses `Decimal` comparison — never f64 for budget arithmetic.
    fn check_resource(&self, input: &ReconciliationInput) -> Result<(), ReconciliationError> {
        if input.actual_cost_usd > input.reserved_budget_usd {
            return Err(ReconciliationError::BudgetOverrun {
                reserved: input.reserved_budget_usd.to_string(),
                actual: input.actual_cost_usd.to_string(),
            });
        }
        Ok(())
    }

    /// Validate a governance proposal against the pool backing invariant.
    ///
    /// Proposals that would increase reward rates beyond pool capacity are rejected.
    /// `requested_increase` is the net new UCR base units the proposal would authorize.
    /// `pool_balance * peg_rate - outstanding` is the available capacity.
    pub fn validate_backing_invariant(
        pool_balance: u64,
        peg_rate: u64,
        outstanding: u64,
        requested_increase: u64,
    ) -> BackingValidationResult {
        let backing = pool_balance.saturating_mul(peg_rate);
        let available_capacity = backing.saturating_sub(outstanding);
        if requested_increase > available_capacity {
            BackingValidationResult::BackingInvariantBreach {
                requested_increase,
                available_capacity,
            }
        } else {
            BackingValidationResult::Ok
        }
    }

    /// Stage 7: quality_score must meet or exceed quality_floor.
    ///
    /// When a `QualityScorer` is configured, its computed score overrides the
    /// caller-supplied `input.quality_score`. On scorer error, falls back to
    /// `input.quality_score` so a scorer failure never hard-blocks reconciliation.
    fn check_acceptance(&self, input: &ReconciliationInput) -> Result<(), ReconciliationError> {
        let effective_score = if let Some(scorer) = &self.quality_scorer {
            let scoring_input = QualityScoringInput {
                work_id: input.work_id.clone(),
                // artifact_hash is a proxy for diff — real diff arrives in Phase 4.
                diff: input.artifact_hash.clone(),
                test_output: String::new(),
                tokens_used: 0,
                wall_seconds: 0,
                baseline_score: input.quality_score,
            };
            match scorer.score(&scoring_input) {
                Ok(computed) => computed,
                Err(_) => input.quality_score,
            }
        } else {
            input.quality_score
        };

        if effective_score < self.quality_floor {
            return Err(ReconciliationError::QualityGateFailed {
                score: effective_score,
                floor: self.quality_floor,
            });
        }
        Ok(())
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use std::sync::Arc;
    use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};

    fn make_state() -> AcceptedProductState {
        AcceptedProductState {
            product_state_id: "state-id-1".to_string(),
            baseline_commit_hash: "abc123".to_string(),
            active_intent_revision: "rev-1".to_string(),
            accepted_contributions: Vec::new(),
            pending_candidates: Vec::new(),
            last_updated_secs: 0,
            seq: 0,
        }
    }

    fn make_evidence() -> Vec<EvidenceRecord> {
        vec![EvidenceRecord::new(
            "work-1",
            SourceType::DeterministicTest,
            "cafebabe".to_string(),
            0,
        )]
    }

    fn make_input() -> ReconciliationInput {
        ReconciliationInput {
            work_id: "work-1".to_string(),
            baseline_commit_hash: "abc123".to_string(),
            authority_grant_id: "grant-1".to_string(),
            authority_grant_expires_secs: 9_999_999_999,
            artifact_hash: "deadbeef".to_string(),
            evidence_records: make_evidence(),
            active_intent_revision: "rev-1".to_string(),
            claimed_intent_revision: "rev-1".to_string(),
            reserved_budget_usd: Decimal::new(100, 0),
            actual_cost_usd: Decimal::new(50, 0),
            quality_score: 0.9,
        }
    }

    #[test]
    fn all_stages_pass_returns_accepted() {
        let engine = ReconciliationEngine::new(0.8);
        let input = make_input();
        let state = make_state();
        let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
        assert!(
            matches!(verdict, ReconciliationVerdict::Accepted),
            "happy path must return Accepted, got {verdict:?}"
        );
    }

    #[test]
    fn stale_baseline_rejected_at_stage_1() {
        let engine = ReconciliationEngine::new(0.8);
        let mut input = make_input();
        input.baseline_commit_hash = "stale-hash".to_string();
        let state = make_state();
        let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
        assert!(
            matches!(
                verdict,
                ReconciliationVerdict::Rejected {
                    stage: ReconciliationStage::Baseline,
                    ..
                }
            ),
            "stale baseline must reject at Baseline, got {verdict:?}"
        );
    }

    #[test]
    fn expired_authority_rejected_at_stage_2() {
        let engine = ReconciliationEngine::new(0.8);
        let mut input = make_input();
        input.authority_grant_expires_secs = 0;
        let state = make_state();
        // now_secs = 1 means the grant (expires=0) is already expired.
        let verdict = engine.reconcile(&input, &state, 1).unwrap();
        assert!(
            matches!(
                verdict,
                ReconciliationVerdict::Rejected {
                    stage: ReconciliationStage::Authority,
                    ..
                }
            ),
            "expired authority must reject at Authority, got {verdict:?}"
        );
    }

    #[test]
    fn empty_artifact_hash_rejected_at_stage_3() {
        let engine = ReconciliationEngine::new(0.8);
        let mut input = make_input();
        input.artifact_hash = String::new();
        let state = make_state();
        let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
        assert!(
            matches!(
                verdict,
                ReconciliationVerdict::Rejected {
                    stage: ReconciliationStage::Artifact,
                    ..
                }
            ),
            "empty artifact hash must reject at Artifact, got {verdict:?}"
        );
    }

    #[test]
    fn executor_claim_only_rejected_at_stage_4() {
        let engine = ReconciliationEngine::new(0.8);
        let mut input = make_input();
        input.evidence_records = vec![
            EvidenceRecord::new("work-1", SourceType::ExecutorClaim, "hash1".to_string(), 0),
            EvidenceRecord::new("work-1", SourceType::ExecutorClaim, "hash2".to_string(), 0),
        ];
        let state = make_state();
        let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
        assert!(
            matches!(
                verdict,
                ReconciliationVerdict::Rejected {
                    stage: ReconciliationStage::Evidence,
                    ..
                }
            ),
            "executor-claim-only evidence must reject at Evidence, got {verdict:?}"
        );
    }

    #[test]
    fn intent_mismatch_rejected_at_stage_5() {
        let engine = ReconciliationEngine::new(0.8);
        let mut input = make_input();
        input.claimed_intent_revision = "rev-99".to_string();
        let state = make_state();
        let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
        assert!(
            matches!(
                verdict,
                ReconciliationVerdict::Rejected {
                    stage: ReconciliationStage::Intent,
                    ..
                }
            ),
            "intent mismatch must reject at Intent, got {verdict:?}"
        );
    }

    #[test]
    fn budget_overrun_rejected_at_stage_6() {
        let engine = ReconciliationEngine::new(0.8);
        let mut input = make_input();
        input.reserved_budget_usd = Decimal::new(10, 0);
        input.actual_cost_usd = Decimal::new(11, 0);
        let state = make_state();
        let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
        assert!(
            matches!(
                verdict,
                ReconciliationVerdict::Rejected {
                    stage: ReconciliationStage::Resource,
                    ..
                }
            ),
            "budget overrun must reject at Resource, got {verdict:?}"
        );
    }

    #[test]
    fn quality_below_floor_rejected_at_stage_7() {
        let engine = ReconciliationEngine::new(0.8);
        let mut input = make_input();
        input.quality_score = 0.0;
        let state = make_state();
        let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
        assert!(
            matches!(
                verdict,
                ReconciliationVerdict::Rejected {
                    stage: ReconciliationStage::Acceptance,
                    ..
                }
            ),
            "quality below floor must reject at Acceptance, got {verdict:?}"
        );
    }

    #[test]
    fn stages_are_sequential_baseline_checked_first() {
        let engine = ReconciliationEngine::new(0.8);
        let mut input = make_input();
        // Trigger both stale baseline (stage 1) and expired authority (stage 2).
        input.baseline_commit_hash = "wrong-hash".to_string();
        input.authority_grant_expires_secs = 0;
        let state = make_state();
        let verdict = engine.reconcile(&input, &state, 1).unwrap();
        assert!(
            matches!(
                verdict,
                ReconciliationVerdict::Rejected {
                    stage: ReconciliationStage::Baseline,
                    ..
                }
            ),
            "baseline must be checked first; expected Baseline rejection, got {verdict:?}"
        );
    }

    // ── Scorer integration tests ──────────────────────────────────────────────

    struct AlwaysOneScorer;
    impl urace_qualification::quality_scorer::QualityScorer for AlwaysOneScorer {
        fn score(
            &self,
            _input: &urace_qualification::quality_scorer::QualityScoringInput,
        ) -> Result<f64, urace_qualification::quality_scorer::QualityScorerError> {
            Ok(1.0)
        }
    }

    struct AlwaysErrScorer;
    impl urace_qualification::quality_scorer::QualityScorer for AlwaysErrScorer {
        fn score(
            &self,
            _input: &urace_qualification::quality_scorer::QualityScoringInput,
        ) -> Result<f64, urace_qualification::quality_scorer::QualityScorerError> {
            Err(
                urace_qualification::quality_scorer::QualityScorerError::ScoringFailed(
                    "test error".to_string(),
                ),
            )
        }
    }

    /// Scorer returning 1.0 must override a low caller-supplied quality_score
    /// and allow acceptance even though the raw score is below the floor.
    #[test]
    fn scorer_overrides_caller_supplied_score() {
        let engine = ReconciliationEngine::with_scorer(0.8, Arc::new(AlwaysOneScorer));
        let mut input = make_input();
        // Caller quality below floor — without scorer this would be Rejected.
        input.quality_score = 0.1;
        let state = make_state();
        let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
        assert!(
            matches!(verdict, ReconciliationVerdict::Accepted),
            "scorer returning 1.0 must override low caller score → Accepted, got {verdict:?}"
        );
    }

    // ── Backing invariant validation tests ───────────────────────────────────

    #[test]
    fn backing_invariant_ok_when_capacity_sufficient() {
        // pool=1000, peg=1 → backing=1000; outstanding=400 → capacity=600; request=500 ≤ 600 → Ok
        let result = ReconciliationEngine::validate_backing_invariant(1000, 1, 400, 500);
        assert_eq!(result, BackingValidationResult::Ok);
    }

    #[test]
    fn backing_invariant_breach_when_request_exceeds_capacity() {
        // pool=100, peg=1 → backing=100; outstanding=80 → capacity=20; request=50 > 20 → Breach
        let result = ReconciliationEngine::validate_backing_invariant(100, 1, 80, 50);
        assert!(
            matches!(
                result,
                BackingValidationResult::BackingInvariantBreach {
                    requested_increase: 50,
                    available_capacity: 20,
                }
            ),
            "got: {result:?}"
        );
    }

    #[test]
    fn backing_invariant_peg_rate_scales_capacity() {
        // pool=50, peg=4 → backing=200; outstanding=100 → capacity=100; request=100 → Ok
        let result = ReconciliationEngine::validate_backing_invariant(50, 4, 100, 100);
        assert_eq!(result, BackingValidationResult::Ok);
        // request=101 > 100 → Breach
        let result2 = ReconciliationEngine::validate_backing_invariant(50, 4, 100, 101);
        assert!(matches!(
            result2,
            BackingValidationResult::BackingInvariantBreach { .. }
        ));
    }

    /// Scorer returning Err must fall back to `input.quality_score`.
    #[test]
    fn scorer_error_falls_back_to_input_score() {
        let state = make_state();

        // Fallback score above floor → accept.
        let engine = ReconciliationEngine::with_scorer(0.8, Arc::new(AlwaysErrScorer));
        let mut input = make_input();
        input.quality_score = 0.9;
        let verdict = engine.reconcile(&input, &state, 1_000).unwrap();
        assert!(
            matches!(verdict, ReconciliationVerdict::Accepted),
            "scorer error fallback to 0.9 must accept, got {verdict:?}"
        );

        // Fallback score below floor → reject.
        let engine2 = ReconciliationEngine::with_scorer(0.8, Arc::new(AlwaysErrScorer));
        let mut input2 = make_input();
        input2.quality_score = 0.1;
        let verdict2 = engine2.reconcile(&input2, &state, 1_000).unwrap();
        assert!(
            matches!(
                verdict2,
                ReconciliationVerdict::Rejected {
                    stage: ReconciliationStage::Acceptance,
                    ..
                }
            ),
            "scorer error fallback to 0.1 must reject at Acceptance, got {verdict2:?}"
        );
    }
}
