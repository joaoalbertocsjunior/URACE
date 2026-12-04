//! Evidence admissibility pipeline — Step 2 of URACE Phase 2.
//!
//! Governs which evidence records are admissible for qualification scoring.
//! `ExecutorClaim` is always inadmissible without corroboration; all other
//! source types are admitted subject to hash and self-validation checks.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use urace_p2p::CollisionDetector;

// ── SourceType ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceType {
    ExecutorClaim,
    DeterministicTest,
    IndependentValidator,
    CryptographicAttestation,
    HumanApproval,
}

impl SourceType {
    /// Returns true for every source type that meets the minimum bar for acceptance.
    /// `ExecutorClaim` never satisfies this; all other variants do.
    pub fn satisfies_acceptance_minimum(&self) -> bool {
        !matches!(self, SourceType::ExecutorClaim)
    }

    /// Numeric tier used to compare strength. Higher = stronger.
    fn tier(&self) -> u8 {
        match self {
            SourceType::ExecutorClaim => 0,
            SourceType::DeterministicTest => 1,
            SourceType::IndependentValidator => 2,
            SourceType::CryptographicAttestation => 3,
            SourceType::HumanApproval => 4,
        }
    }
}

// ── EvidenceRecord ────────────────────────────────────────────────────────────

/// A single piece of evidence tied to a work item.
///
/// `payload_hash` must be the lowercase hex SHA-256 of the raw evidence bytes.
/// `submitter_peer_id` and `submitter_reputation_snapshot` support G-10
/// attribution: callers should populate them when the evidence originates from
/// a remote peer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceRecord {
    /// UUID v7 identifier for this record.
    pub evidence_id: String,
    pub work_id: String,
    pub source_type: SourceType,
    /// Lowercase hex SHA-256 of the evidence payload bytes.
    pub payload_hash: String,
    pub recorded_at_secs: u64,
    // G-10 attribution
    pub submitter_peer_id: Option<String>,
    pub submitter_reputation_snapshot: Option<u64>,
}

impl EvidenceRecord {
    /// Convenience constructor — generates a UUID v7 `evidence_id` automatically.
    pub fn new(
        work_id: impl Into<String>,
        source_type: SourceType,
        payload_hash: impl Into<String>,
        recorded_at_secs: u64,
    ) -> Self {
        Self {
            evidence_id: uuid::Uuid::now_v7().to_string(),
            work_id: work_id.into(),
            source_type,
            payload_hash: payload_hash.into(),
            recorded_at_secs,
            submitter_peer_id: None,
            submitter_reputation_snapshot: None,
        }
    }
}

// ── EvidenceAdmissibilityError ────────────────────────────────────────────────

#[derive(Debug, Error)]
pub enum EvidenceAdmissibilityError {
    #[error("executor claim evidence is inadmissible without corroboration")]
    ExecutorClaimOnly,
    #[error("evidence payload hash mismatch")]
    HashMismatch,
    #[error("submitter peer attempted self-validation: {submitter_peer_id}")]
    SelfValidation { submitter_peer_id: String },
    #[error("evidence record missing required field: {0}")]
    MissingField(String),
    #[error("collusion detected: submitter {submitter_peer_id} and validator {validator_peer_id} share a reputation graph edge")]
    Collusion {
        submitter_peer_id: String,
        validator_peer_id: String,
    },
}

// ── EvidenceAdmissibilityPipeline ─────────────────────────────────────────────

pub struct EvidenceAdmissibilityPipeline;

impl EvidenceAdmissibilityPipeline {
    pub fn new() -> Self {
        Self
    }

    /// Returns `Ok(())` when the record is admissible.
    ///
    /// Rules applied in order:
    /// 1. `ExecutorClaim` is always `Err(ExecutorClaimOnly)`.
    /// 2. When `source_type == IndependentValidator` and `submitter_peer_id` is
    ///    `Some(id)`, `validator_peer_id` must be `Some(v)` where `v != id`;
    ///    otherwise `Err(SelfValidation)`.
    /// 3. G-10: When `collision_detector` is `Some(cd)` and both submitter and
    ///    validator peer IDs are present and distinct, `cd.shares_edge()` must
    ///    return false; otherwise `Err(Collusion)`.
    /// 4. The SHA-256 hex of `payload_bytes` must match `record.payload_hash`;
    ///    otherwise `Err(HashMismatch)`.
    pub fn assess(
        &self,
        record: &EvidenceRecord,
        payload_bytes: &[u8],
        validator_peer_id: Option<&str>,
        collision_detector: Option<&dyn CollisionDetector>,
    ) -> Result<(), EvidenceAdmissibilityError> {
        // Rule 1 — executor claims are always inadmissible.
        if record.source_type == SourceType::ExecutorClaim {
            return Err(EvidenceAdmissibilityError::ExecutorClaimOnly);
        }

        // Rule 2 — self-validation guard for IndependentValidator records.
        if record.source_type == SourceType::IndependentValidator {
            if let Some(submitter) = &record.submitter_peer_id {
                match validator_peer_id {
                    Some(v) if v == submitter.as_str() => {
                        return Err(EvidenceAdmissibilityError::SelfValidation {
                            submitter_peer_id: submitter.clone(),
                        });
                    }
                    None => {
                        return Err(EvidenceAdmissibilityError::SelfValidation {
                            submitter_peer_id: submitter.clone(),
                        });
                    }
                    Some(_) => {}
                }
            }

            // Rule 3 — G-10 collusion check: distinct peers sharing a graph edge are rejected.
            if let (Some(cd), Some(submitter), Some(validator)) = (
                collision_detector,
                record.submitter_peer_id.as_deref(),
                validator_peer_id,
            ) {
                if validator != submitter && cd.shares_edge(submitter, validator) {
                    return Err(EvidenceAdmissibilityError::Collusion {
                        submitter_peer_id: submitter.to_string(),
                        validator_peer_id: validator.to_string(),
                    });
                }
            }
        }

        // Rule 4 — payload integrity check.
        let computed = hex::encode(Sha256::digest(payload_bytes));
        if computed != record.payload_hash {
            return Err(EvidenceAdmissibilityError::HashMismatch);
        }

        Ok(())
    }

    /// Returns the strongest `SourceType` present across all records.
    ///
    /// Returns `Err(ExecutorClaimOnly)` only when every record is an
    /// `ExecutorClaim`; mixed sets return the highest-tier non-claim type.
    pub fn strongest_source(
        records: &[EvidenceRecord],
    ) -> Result<SourceType, EvidenceAdmissibilityError> {
        let best = records
            .iter()
            .filter(|r| r.source_type != SourceType::ExecutorClaim)
            .max_by_key(|r| r.source_type.tier());

        match best {
            Some(r) => Ok(r.source_type.clone()),
            None => Err(EvidenceAdmissibilityError::ExecutorClaimOnly),
        }
    }
}

impl Default for EvidenceAdmissibilityPipeline {
    fn default() -> Self {
        Self::new()
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn make_hash(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    fn record(source_type: SourceType, payload_bytes: &[u8]) -> EvidenceRecord {
        EvidenceRecord::new("work-1", source_type, make_hash(payload_bytes), 0)
    }

    #[test]
    fn executor_claim_is_inadmissible() {
        let pipeline = EvidenceAdmissibilityPipeline::new();
        let payload = b"some result";
        let rec = record(SourceType::ExecutorClaim, payload);
        let err = pipeline.assess(&rec, payload, None, None).unwrap_err();
        assert!(
            matches!(err, EvidenceAdmissibilityError::ExecutorClaimOnly),
            "expected ExecutorClaimOnly, got {err}"
        );
    }

    #[test]
    fn deterministic_test_is_admissible() {
        let pipeline = EvidenceAdmissibilityPipeline::new();
        let payload = b"deterministic output";
        let rec = record(SourceType::DeterministicTest, payload);
        pipeline
            .assess(&rec, payload, None, None)
            .expect("DeterministicTest with correct hash must be admissible");
    }

    #[test]
    fn self_validation_rejected() {
        let pipeline = EvidenceAdmissibilityPipeline::new();
        let payload = b"validator output";
        let mut rec = record(SourceType::IndependentValidator, payload);
        rec.submitter_peer_id = Some("peer-abc".to_string());

        // Same peer acting as both submitter and validator.
        let err = pipeline
            .assess(&rec, payload, Some("peer-abc"), None)
            .unwrap_err();
        assert!(
            matches!(
                err,
                EvidenceAdmissibilityError::SelfValidation { submitter_peer_id: ref id }
                    if id == "peer-abc"
            ),
            "expected SelfValidation, got {err}"
        );
    }

    #[test]
    fn hash_mismatch_rejected() {
        let pipeline = EvidenceAdmissibilityPipeline::new();
        let payload = b"correct payload";
        let rec = record(SourceType::DeterministicTest, payload);
        let err = pipeline
            .assess(&rec, b"wrong payload", None, None)
            .unwrap_err();
        assert!(
            matches!(err, EvidenceAdmissibilityError::HashMismatch),
            "expected HashMismatch, got {err}"
        );
    }

    #[test]
    fn strongest_source_all_executor_claim_fails() {
        let payload = b"x";
        let records = vec![
            record(SourceType::ExecutorClaim, payload),
            record(SourceType::ExecutorClaim, payload),
        ];
        let err = EvidenceAdmissibilityPipeline::strongest_source(&records).unwrap_err();
        assert!(
            matches!(err, EvidenceAdmissibilityError::ExecutorClaimOnly),
            "expected ExecutorClaimOnly, got {err}"
        );
    }

    #[test]
    fn strongest_source_returns_highest_tier() {
        let payload = b"x";
        let records = vec![
            record(SourceType::ExecutorClaim, payload),
            record(SourceType::DeterministicTest, payload),
            record(SourceType::IndependentValidator, payload),
            record(SourceType::HumanApproval, payload),
            record(SourceType::CryptographicAttestation, payload),
        ];
        let strongest = EvidenceAdmissibilityPipeline::strongest_source(&records)
            .expect("mixed set must return Ok");
        assert_eq!(
            strongest,
            SourceType::HumanApproval,
            "HumanApproval has the highest tier"
        );
    }

    // ── G-10 collusion tests ──────────────────────────────────────────────────

    struct AlwaysColludeDetector;
    impl urace_p2p::CollisionDetector for AlwaysColludeDetector {
        fn shares_edge(&self, _a: &str, _b: &str) -> bool {
            true
        }
    }

    #[test]
    fn collusion_rejected() {
        let pipeline = EvidenceAdmissibilityPipeline::new();
        let payload = b"colluded output";
        let mut rec = record(SourceType::IndependentValidator, payload);
        rec.submitter_peer_id = Some("peer-a".to_string());

        let detector = AlwaysColludeDetector;
        let err = pipeline
            .assess(&rec, payload, Some("peer-b"), Some(&detector))
            .unwrap_err();
        assert!(
            matches!(
                err,
                EvidenceAdmissibilityError::Collusion {
                    ref submitter_peer_id,
                    ref validator_peer_id,
                } if submitter_peer_id == "peer-a" && validator_peer_id == "peer-b"
            ),
            "expected Collusion, got {err}"
        );
    }

    #[test]
    fn non_colluding_peers_admitted() {
        let pipeline = EvidenceAdmissibilityPipeline::new();
        let payload = b"independent output";
        let mut rec = record(SourceType::IndependentValidator, payload);
        rec.submitter_peer_id = Some("peer-x".to_string());

        let detector = urace_p2p::NoOpCollisionDetector;
        pipeline
            .assess(&rec, payload, Some("peer-y"), Some(&detector))
            .expect("non-colluding peers must be admitted");
    }

    #[test]
    fn no_detector_no_collusion_check() {
        let pipeline = EvidenceAdmissibilityPipeline::new();
        let payload = b"output without detector";
        let mut rec = record(SourceType::IndependentValidator, payload);
        rec.submitter_peer_id = Some("peer-m".to_string());

        // No collision_detector supplied — collusion check is skipped entirely.
        pipeline
            .assess(&rec, payload, Some("peer-n"), None)
            .expect("absence of detector must skip collusion check");
    }
}
