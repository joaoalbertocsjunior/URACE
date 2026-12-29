//! Qualification engine: score_delta computation and mint-trigger logic.
//!
//! # Key invariants
//! - `qualify()` only sets `mint_entitlement = Some(…)` when `score_delta > 0`.
//!   Zero or negative deltas NEVER trigger minting.
//! - `UNIT = 100_000_000` (10^8 UCR base units).
//! - Mint triggers only on qualified acceptance — never on zero or negative score_delta.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_economics::{EconomicEntitlement, EntitlementReason, QualityDimensions};

use crate::mint_gate_proof::{MintGateError, MintGateProof};
use crate::multi_evaluator::{ConsensusResult, MIN_EVALUATOR_COUNT};
use crate::UNIT;

#[derive(Debug, Error)]
pub enum QualificationError {
    #[error("invalid score: {0}")]
    InvalidScore(String),
    #[error("consensus not reached: {0}")]
    ConsensusNotReached(String),
    #[error("mint gate proof error: {0}")]
    MintGateProof(#[from] MintGateError),
}

/// A qualification score capturing baseline and candidate metric values.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualificationScore {
    /// The metric value of the baseline (accepted) product.
    pub baseline_score: i64,
    /// The metric value of the candidate.
    pub candidate_score: i64,
    /// Delta: candidate_score - baseline_score. Positive means improvement.
    pub score_delta: i64,
}

impl QualificationScore {
    /// Create a new score and compute the delta.
    pub fn new(baseline_score: i64, candidate_score: i64) -> Self {
        QualificationScore {
            baseline_score,
            candidate_score,
            score_delta: candidate_score - baseline_score,
        }
    }
}

/// Result of running the qualification engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualificationResult {
    pub trial_id: String,
    pub feature_id: String,
    pub score: QualificationScore,
    /// Economic entitlement issued when score_delta > 0; `None` otherwise.
    /// Replaces the deprecated `should_mint: bool` field.
    #[serde(default)]
    pub mint_entitlement: Option<EconomicEntitlement>,
    /// Mint amount in base UCR units (None when no entitlement).
    pub mint_amount: Option<u64>,
    /// Verifiable proof that score_delta > 0 (present when mint_entitlement is Some).
    /// Any recipient of this result can call `mint_proof.verify()` to confirm
    /// the mint was legitimately triggered without trusting the sender.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mint_proof: Option<MintGateProof>,
    /// Per-dimension quality breakdown derived from `score_delta`.
    ///
    /// `None` for results produced before multi-dimensional scoring was introduced.
    /// Migration path: populated via `QualityDimensions::from_scalar(score_delta)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality_dimensions: Option<QualityDimensions>,
}

/// Qualification engine: evaluates a trial and determines minting eligibility.
pub struct QualificationEngine;

impl QualificationEngine {
    pub fn new() -> Self {
        QualificationEngine
    }

    /// Qualify with a meta-logic quality multiplier (1.0–1.30).
    ///
    /// `meta_multiplier` is computed by `MetaLogicEvidence::multiplier()` in
    /// `urace-exchange`.  Pass `1.0` when no cross-language evidence exists.
    /// The multiplier scales the raw `score_delta` before clamping to the peer
    /// cap, allowing better-proven features to earn proportionally more tokens.
    ///
    /// # Invariant
    /// - Multiplier is clamped to [1.0, 1.30] regardless of caller value.
    /// - `mint_entitlement` invariant is unchanged: only positive deltas mint.
    pub fn qualify_with_meta_logic(
        &self,
        trial_id: &str,
        feature_id: &str,
        baseline_score: i64,
        candidate_score: i64,
        meta_multiplier: f64,
    ) -> Result<QualificationResult, QualificationError> {
        let score = QualificationScore::new(baseline_score, candidate_score);
        let should_mint = score.score_delta > 0;
        let mint_amount = if should_mint {
            let peer_cap_units: u64 = 50 * UNIT;
            let multiplier = meta_multiplier.clamp(1.0, 1.30);
            let raw = (score.score_delta as f64 * multiplier) as u64;
            Some(raw.clamp(1, peer_cap_units))
        } else {
            None
        };
        let mint_proof = if should_mint {
            Some(MintGateProof::generate(
                trial_id,
                score.score_delta as f64,
                feature_id,
            )?)
        } else {
            None
        };
        let mint_entitlement = mint_amount.map(|amount| {
            EconomicEntitlement::new(
                feature_id,
                amount,
                EntitlementReason::ContributionReward {
                    score_delta: score.score_delta,
                },
                0,
                trial_id,
            )
        });

        Ok(QualificationResult {
            trial_id: trial_id.to_owned(),
            feature_id: feature_id.to_owned(),
            quality_dimensions: Some(QualityDimensions::from_scalar(score.score_delta as f64)),
            score,
            mint_entitlement,
            mint_amount,
            mint_proof,
        })
    }

    /// Qualify a trial run. Minting is authorised **only** when `score_delta > 0`.
    ///
    /// A `MintGateProof` is generated and embedded in the result whenever
    /// `mint_entitlement` is Some.  Downstream recipients can call
    /// `result.mint_proof.as_ref().unwrap().verify()` to confirm the mint
    /// without trusting the submitting node.
    ///
    /// # Invariant
    /// - `result.mint_entitlement.is_some()` IFF `score.score_delta > 0`.
    /// - Zero or negative score_delta never produce a mint.
    pub fn qualify(
        &self,
        trial_id: &str,
        feature_id: &str,
        baseline_score: i64,
        candidate_score: i64,
    ) -> Result<QualificationResult, QualificationError> {
        let score = QualificationScore::new(baseline_score, candidate_score);

        // §mint-invariant: only positive score_delta authorises minting.
        let should_mint = score.score_delta > 0;
        let peer_cap_units: u64 = 50 * UNIT;
        let (mint_amount, mint_proof) = if should_mint {
            let raw = (score.score_delta as u64).clamp(1, peer_cap_units);
            let proof = MintGateProof::generate(trial_id, score.score_delta as f64, feature_id)?;
            (Some(raw), Some(proof))
        } else {
            (None, None)
        };
        let mint_entitlement = mint_amount.map(|amount| {
            EconomicEntitlement::new(
                feature_id,
                amount,
                EntitlementReason::ContributionReward {
                    score_delta: score.score_delta,
                },
                0,
                trial_id,
            )
        });

        Ok(QualificationResult {
            trial_id: trial_id.to_owned(),
            feature_id: feature_id.to_owned(),
            quality_dimensions: Some(QualityDimensions::from_scalar(score.score_delta as f64)),
            score,
            mint_entitlement,
            mint_amount,
            mint_proof,
        })
    }

    /// Qualify with a distributed `ConsensusResult` from `MultiEvaluatorRound`.
    ///
    /// Minting is authorised only when **all three** conditions hold:
    /// 1. `consensus` is `ConsensusResult::Approved` (strict evaluator majority).
    /// 2. The vote count meets `MIN_EVALUATOR_COUNT` (≥ 3 independent evaluators).
    /// 3. `score_delta > 0`.
    ///
    /// The mean evaluator score from the consensus result scales the mint amount
    /// by up to 1.0× (poor quality → lower reward), clamped to `[0.0, 1.0]`.
    /// This penalises work that barely passes the majority threshold.
    pub fn qualify_with_consensus(
        &self,
        trial_id: &str,
        feature_id: &str,
        baseline_score: i64,
        candidate_score: i64,
        consensus: &ConsensusResult,
    ) -> Result<QualificationResult, QualificationError> {
        let (mean_score, vote_count) = match consensus {
            ConsensusResult::Approved {
                mean_score,
                vote_count,
            } => (*mean_score, *vote_count),
            ConsensusResult::Rejected {
                approve_count,
                reject_count,
            } => {
                return Err(QualificationError::ConsensusNotReached(format!(
                    "evaluators rejected: {approve_count} approve, {reject_count} reject"
                )));
            }
            ConsensusResult::Pending {
                votes_received,
                votes_needed,
            } => {
                return Err(QualificationError::ConsensusNotReached(format!(
                    "pending: {votes_received}/{votes_needed} votes"
                )));
            }
        };

        if vote_count < MIN_EVALUATOR_COUNT {
            return Err(QualificationError::ConsensusNotReached(format!(
                "insufficient evaluators: {vote_count} < {MIN_EVALUATOR_COUNT}"
            )));
        }

        let base = self.qualify(trial_id, feature_id, baseline_score, candidate_score)?;
        if base.mint_entitlement.is_none() {
            return Ok(base);
        }

        // Scale mint amount by mean evaluator score (quality signal).
        let peer_cap_units: u64 = 50 * UNIT;
        let quality_factor = mean_score.clamp(0.0, 1.0);
        let scaled = ((base.mint_amount.unwrap_or(0) as f64) * quality_factor) as u64;
        let mint_amount = Some(scaled.clamp(1, peer_cap_units));
        let score_delta = base.score.score_delta;
        let trial_id_owned = base.trial_id.clone();
        let feature_id_owned = base.feature_id.clone();
        let mint_entitlement = mint_amount.map(|amount| {
            EconomicEntitlement::new(
                &feature_id_owned,
                amount,
                EntitlementReason::ContributionReward { score_delta },
                0,
                &trial_id_owned,
            )
        });

        Ok(QualificationResult {
            mint_amount,
            mint_entitlement,
            ..base
        })
    }
}

impl Default for QualificationEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_delta_enables_mint() {
        let engine = QualificationEngine::new();
        let result = engine.qualify("trial-1", "feat-a", 100, 105).unwrap();
        assert_eq!(result.score.score_delta, 5);
        assert!(
            result.mint_entitlement.is_some(),
            "score_delta=5 must yield an entitlement"
        );
        assert!(result.mint_amount.is_some());
        assert_eq!(result.mint_amount.unwrap(), 5);
        // MintGateProof must be present and verifiable
        let proof = result
            .mint_proof
            .as_ref()
            .expect("proof must exist when minting");
        assert!(proof.verify().is_ok(), "mint proof must verify");
    }

    #[test]
    fn no_mint_proof_when_no_mint() {
        let engine = QualificationEngine::new();
        let result = engine.qualify("t", "f", 100, 100).unwrap();
        assert!(result.mint_proof.is_none(), "no proof when no mint");
    }

    #[test]
    fn qualify_with_consensus_approved_mints() {
        use crate::multi_evaluator::{EvaluatorVote, MultiEvaluatorRound};
        let engine = QualificationEngine::new();
        let mut round = MultiEvaluatorRound::new("work-1", MIN_EVALUATOR_COUNT);
        for i in 0..MIN_EVALUATOR_COUNT {
            round
                .submit_vote(&format!("e{i}"), EvaluatorVote::Approve { score: 0.9 })
                .unwrap();
        }
        let consensus = round.current_result();
        let result = engine
            .qualify_with_consensus("trial-c", "feat-c", 100, 110, &consensus)
            .unwrap();
        assert!(
            result.mint_entitlement.is_some(),
            "approved consensus must yield entitlement"
        );
        assert!(result.mint_proof.is_some());
        // mean_score=0.9, raw delta=10 → scaled = floor(10 * 0.9) = 9
        assert_eq!(result.mint_amount.unwrap(), 9);
    }

    #[test]
    fn qualify_with_consensus_rejected_does_not_mint() {
        use crate::multi_evaluator::{EvaluatorVote, MultiEvaluatorRound};
        let engine = QualificationEngine::new();
        let mut round = MultiEvaluatorRound::new("work-2", MIN_EVALUATOR_COUNT);
        round
            .submit_vote(
                "e1",
                EvaluatorVote::Reject {
                    reason: "bad".into(),
                },
            )
            .unwrap();
        round
            .submit_vote(
                "e2",
                EvaluatorVote::Reject {
                    reason: "bad".into(),
                },
            )
            .unwrap();
        round
            .submit_vote("e3", EvaluatorVote::Approve { score: 0.9 })
            .unwrap();
        let consensus = round.current_result();
        let err = engine
            .qualify_with_consensus("trial-r", "feat-r", 100, 110, &consensus)
            .unwrap_err();
        assert!(matches!(err, QualificationError::ConsensusNotReached(_)));
    }

    #[test]
    fn qualify_with_consensus_pending_errors() {
        use crate::multi_evaluator::{EvaluatorVote, MultiEvaluatorRound};
        let engine = QualificationEngine::new();
        let mut round = MultiEvaluatorRound::new("work-3", MIN_EVALUATOR_COUNT);
        round
            .submit_vote("e1", EvaluatorVote::Approve { score: 1.0 })
            .unwrap();
        let consensus = round.current_result(); // Pending
        let err = engine
            .qualify_with_consensus("trial-p", "feat-p", 100, 110, &consensus)
            .unwrap_err();
        assert!(matches!(err, QualificationError::ConsensusNotReached(_)));
    }

    #[test]
    fn zero_delta_does_not_mint() {
        let engine = QualificationEngine::new();
        let result = engine.qualify("trial-1", "feat-a", 100, 100).unwrap();
        assert_eq!(result.score.score_delta, 0);
        assert!(
            result.mint_entitlement.is_none(),
            "score_delta=0 must NOT yield entitlement"
        );
        assert!(result.mint_amount.is_none());
    }

    #[test]
    fn negative_delta_does_not_mint() {
        let engine = QualificationEngine::new();
        let result = engine.qualify("trial-1", "feat-a", 100, 90).unwrap();
        assert_eq!(result.score.score_delta, -10);
        assert!(
            result.mint_entitlement.is_none(),
            "negative score_delta must NOT yield entitlement"
        );
        assert!(result.mint_amount.is_none());
    }

    #[test]
    fn unit_constant_is_correct() {
        // UNIT = 10^8 UCR base units
        assert_eq!(UNIT, 100_000_000u64);
    }

    #[test]
    fn mint_amount_clamped_to_peer_cap() {
        let engine = QualificationEngine::new();
        let huge_delta = (50 * UNIT as i64) + 1_000_000;
        let result = engine.qualify("trial-1", "feat-a", 0, huge_delta).unwrap();
        assert!(result.mint_entitlement.is_some());
        assert_eq!(result.mint_amount.unwrap(), 50 * UNIT);
    }

    #[test]
    fn meta_logic_multiplier_scales_mint() {
        let engine = QualificationEngine::new();
        // delta=100, multiplier=1.20 → 120 tokens
        let result = engine
            .qualify_with_meta_logic("t1", "f1", 0, 100, 1.20)
            .unwrap();
        assert!(result.mint_entitlement.is_some());
        assert_eq!(result.mint_amount.unwrap(), 120);
    }

    #[test]
    fn meta_logic_no_evidence_uses_1x() {
        let engine = QualificationEngine::new();
        let r1 = engine.qualify("t", "f", 0, 50).unwrap();
        let r2 = engine
            .qualify_with_meta_logic("t", "f", 0, 50, 1.0)
            .unwrap();
        assert_eq!(r1.mint_amount.unwrap(), r2.mint_amount.unwrap());
    }

    #[test]
    fn meta_logic_multiplier_clamped_to_1_30() {
        let engine = QualificationEngine::new();
        // multiplier=2.0 is clamped to 1.30 → 100 * 1.30 = 130
        let result = engine
            .qualify_with_meta_logic("t", "f", 0, 100, 2.0)
            .unwrap();
        assert_eq!(result.mint_amount.unwrap(), 130);
    }

    #[test]
    fn meta_logic_negative_delta_does_not_mint() {
        let engine = QualificationEngine::new();
        let result = engine
            .qualify_with_meta_logic("t", "f", 100, 90, 1.30)
            .unwrap();
        assert!(result.mint_entitlement.is_none());
        assert!(result.mint_amount.is_none());
    }
}
