//! `AcceptedStateResolver` — Step 3 of URACE Phase 2.
//!
//! Owns the hard invariant: `git HEAD` must never advance the canonical accepted
//! product state without passing the Quality & Acceptance Gate.
//!
//! Two pre-mutation guards are enforced inside `accept_candidate()` before any
//! state is mutated:
//!   1. `quality_gate_passed` must be `true`.
//!   2. At least one `EvidenceRecord` must have a source type other than
//!      `ExecutorClaim` (checked via `EvidenceAdmissibilityPipeline::strongest_source`).

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_qualification::evidence_admissibility::{EvidenceAdmissibilityPipeline, EvidenceRecord};

// ── Domain types ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptedProductState {
    /// UUID v7 — updated on every accepted-state advance.
    pub product_state_id: String,
    pub baseline_commit_hash: String,
    pub active_intent_revision: String,
    pub accepted_contributions: Vec<AcceptedContribution>,
    pub pending_candidates: Vec<PendingCandidate>,
    pub last_updated_secs: u64,
    /// Monotonically increasing; gap signals tampering.
    pub seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptedContribution {
    /// UUID v7.
    pub contribution_id: String,
    pub work_id: String,
    pub accepted_at_secs: u64,
    pub evidence_record_ids: Vec<String>,
    pub quality_gate_score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingCandidate {
    /// UUID v7.
    pub candidate_id: String,
    pub work_id: String,
    pub submitted_at_secs: u64,
    pub evidence_record_ids: Vec<String>,
}

// ── Error ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Error)]
pub enum AcceptedStateError {
    #[error("attempted to advance accepted state without passing quality gate")]
    QualityGateNotPassed,
    #[error("contribution {0} has no admissible evidence (executor claim only)")]
    NoAdmissibleEvidence(String),
    #[error("candidate {0} not found in pending set")]
    CandidateNotFound(String),
    #[error("seq discontinuity: expected {expected}, got {got}")]
    SeqDiscontinuity { expected: u64, got: u64 },
    #[error("serialization error: {0}")]
    Serialization(String),
    #[error("io error: {0}")]
    Io(String),
}

// ── AcceptedStateResolver ─────────────────────────────────────────────────────

pub struct AcceptedStateResolver {
    state: Mutex<AcceptedProductState>,
}

impl AcceptedStateResolver {
    pub fn new(initial: AcceptedProductState) -> Self {
        Self {
            state: Mutex::new(initial),
        }
    }

    /// Load from a JSON file at `path`; create a fresh state if the file does not exist.
    ///
    /// Returns `Err(Serialization)` when the file exists but cannot be parsed.
    pub fn load_or_create(
        path: &Path,
        baseline_commit_hash: String,
        intent_revision: String,
    ) -> Result<Self, AcceptedStateError> {
        if path.exists() {
            let raw =
                std::fs::read_to_string(path).map_err(|e| AcceptedStateError::Io(e.to_string()))?;
            let state: AcceptedProductState = serde_json::from_str(&raw)
                .map_err(|e| AcceptedStateError::Serialization(e.to_string()))?;
            Ok(Self::new(state))
        } else {
            let fresh = AcceptedProductState {
                product_state_id: uuid::Uuid::now_v7().to_string(),
                baseline_commit_hash,
                active_intent_revision: intent_revision,
                accepted_contributions: Vec::new(),
                pending_candidates: Vec::new(),
                last_updated_secs: now_secs(),
                seq: 0,
            };
            Ok(Self::new(fresh))
        }
    }

    /// Promote a pending candidate to accepted.
    ///
    /// HARD INVARIANTS — both checked before any state mutation:
    /// 1. `quality_gate_passed` must be `true`; else `Err(QualityGateNotPassed)`.
    /// 2. `evidence_records` must include at least one record where
    ///    `source_type != ExecutorClaim`; else `Err(NoAdmissibleEvidence)`.
    pub fn accept_candidate(
        &self,
        candidate_id: &str,
        quality_gate_passed: bool,
        evidence_records: &[EvidenceRecord],
        quality_score: f64,
    ) -> Result<AcceptedProductState, AcceptedStateError> {
        // Guard 1 — quality gate must have passed before we touch state.
        if !quality_gate_passed {
            return Err(AcceptedStateError::QualityGateNotPassed);
        }

        // Guard 2 — at least one non-executor-claim evidence source required.
        EvidenceAdmissibilityPipeline::strongest_source(evidence_records)
            .map_err(|_| AcceptedStateError::NoAdmissibleEvidence(candidate_id.to_string()))?;

        // Both guards passed — mutate state.
        let mut state = self.state.lock();

        let idx = state
            .pending_candidates
            .iter()
            .position(|c| c.candidate_id == candidate_id)
            .ok_or_else(|| AcceptedStateError::CandidateNotFound(candidate_id.to_string()))?;

        let candidate = state.pending_candidates.remove(idx);

        let now = now_secs();
        let contribution = AcceptedContribution {
            contribution_id: uuid::Uuid::now_v7().to_string(),
            work_id: candidate.work_id,
            accepted_at_secs: now,
            evidence_record_ids: evidence_records
                .iter()
                .map(|r| r.evidence_id.clone())
                .collect(),
            quality_gate_score: quality_score,
        };

        state.accepted_contributions.push(contribution);
        state.seq += 1;
        state.last_updated_secs = now;
        state.product_state_id = uuid::Uuid::now_v7().to_string();

        Ok(state.clone())
    }

    /// Register a new pending candidate (does NOT advance accepted state).
    ///
    /// Returns the new candidate_id (uuid v7).
    pub fn register_candidate(
        &self,
        work_id: String,
        evidence_record_ids: Vec<String>,
    ) -> Result<String, AcceptedStateError> {
        let candidate_id = uuid::Uuid::now_v7().to_string();
        let candidate = PendingCandidate {
            candidate_id: candidate_id.clone(),
            work_id,
            submitted_at_secs: now_secs(),
            evidence_record_ids,
        };
        self.state.lock().pending_candidates.push(candidate);
        Ok(candidate_id)
    }

    /// Return a snapshot of the current accepted state.
    pub fn snapshot(&self) -> AcceptedProductState {
        self.state.lock().clone()
    }

    /// Remove pending candidates older than `max_age_secs`; returns count removed.
    pub fn gc_stale_candidates(&self, max_age_secs: u64) -> usize {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut state = self.state.lock();
        let before = state.pending_candidates.len();
        state
            .pending_candidates
            .retain(|c| now.saturating_sub(c.submitted_at_secs) < max_age_secs);
        before.saturating_sub(state.pending_candidates.len())
    }

    /// True if the given commit hash matches the current baseline.
    ///
    /// Callers MUST check this before dispatching work to an executor.
    pub fn is_valid_baseline(&self, commit_hash: &str) -> bool {
        self.state.lock().baseline_commit_hash == commit_hash
    }

    /// Persist the current state to a JSON file.
    pub fn persist(&self, path: &Path) -> Result<(), AcceptedStateError> {
        let state = self.state.lock();
        let json = serde_json::to_string_pretty(&*state)
            .map_err(|e| AcceptedStateError::Serialization(e.to_string()))?;
        std::fs::write(path, json).map_err(|e| AcceptedStateError::Io(e.to_string()))
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};

    fn fresh_resolver() -> AcceptedStateResolver {
        let state = AcceptedProductState {
            product_state_id: uuid::Uuid::now_v7().to_string(),
            baseline_commit_hash: "abc123".to_string(),
            active_intent_revision: "rev-1".to_string(),
            accepted_contributions: Vec::new(),
            pending_candidates: Vec::new(),
            last_updated_secs: 0,
            seq: 0,
        };
        AcceptedStateResolver::new(state)
    }

    /// Creates a `DeterministicTest` evidence record with a valid SHA-256 hash.
    fn make_deterministic_test_evidence(work_id: &str) -> EvidenceRecord {
        let payload = format!("deterministic-test-payload-{work_id}");
        let hash = hex::encode(Sha256::digest(payload.as_bytes()));
        EvidenceRecord::new(work_id, SourceType::DeterministicTest, hash, 0)
    }

    fn executor_claim_evidence(work_id: &str) -> EvidenceRecord {
        let payload = format!("executor-claim-payload-{work_id}");
        let hash = hex::encode(Sha256::digest(payload.as_bytes()));
        EvidenceRecord::new(work_id, SourceType::ExecutorClaim, hash, 0)
    }

    #[test]
    fn accept_requires_quality_gate_pass() {
        let resolver = fresh_resolver();
        let candidate_id = resolver
            .register_candidate("work-1".to_string(), vec![])
            .expect("register must succeed");
        let evidence = vec![make_deterministic_test_evidence("work-1")];
        let err = resolver
            .accept_candidate(&candidate_id, false, &evidence, 0.9)
            .expect_err("must fail without quality gate");
        assert!(
            matches!(err, AcceptedStateError::QualityGateNotPassed),
            "expected QualityGateNotPassed, got {err}"
        );
        // Confirm state was not mutated.
        let snap = resolver.snapshot();
        assert_eq!(snap.seq, 0, "seq must remain 0 after gate rejection");
        assert_eq!(
            snap.pending_candidates.len(),
            1,
            "candidate must remain pending"
        );
    }

    #[test]
    fn accept_rejects_executor_claim_only_evidence() {
        let resolver = fresh_resolver();
        let candidate_id = resolver
            .register_candidate("work-2".to_string(), vec![])
            .expect("register must succeed");
        let evidence = vec![
            executor_claim_evidence("work-2"),
            executor_claim_evidence("work-2"),
        ];
        let err = resolver
            .accept_candidate(&candidate_id, true, &evidence, 0.9)
            .expect_err("must fail with executor-claim-only evidence");
        assert!(
            matches!(err, AcceptedStateError::NoAdmissibleEvidence(_)),
            "expected NoAdmissibleEvidence, got {err}"
        );
        // State must not have advanced.
        let snap = resolver.snapshot();
        assert_eq!(snap.seq, 0, "seq must remain 0 after evidence rejection");
        assert_eq!(
            snap.pending_candidates.len(),
            1,
            "candidate must remain pending"
        );
    }

    #[test]
    fn accept_candidate_not_found() {
        let resolver = fresh_resolver();
        let evidence = vec![make_deterministic_test_evidence("work-3")];
        let err = resolver
            .accept_candidate("nonexistent-id", true, &evidence, 0.9)
            .expect_err("must fail for unknown candidate");
        assert!(
            matches!(err, AcceptedStateError::CandidateNotFound(_)),
            "expected CandidateNotFound, got {err}"
        );
    }

    #[test]
    fn accept_promotes_pending_to_accepted() {
        let resolver = fresh_resolver();
        let candidate_id = resolver
            .register_candidate("work-4".to_string(), vec![])
            .expect("register must succeed");
        let evidence = vec![make_deterministic_test_evidence("work-4")];
        let snap = resolver
            .accept_candidate(&candidate_id, true, &evidence, 0.95)
            .expect("happy path must succeed");

        assert!(
            snap.pending_candidates.is_empty(),
            "pending must be empty after accept"
        );
        assert_eq!(
            snap.accepted_contributions.len(),
            1,
            "one contribution expected"
        );
        assert_eq!(snap.accepted_contributions[0].work_id, "work-4");
        assert!(
            (snap.accepted_contributions[0].quality_gate_score - 0.95).abs() < f64::EPSILON,
            "quality score must round-trip"
        );
    }

    #[test]
    fn seq_increments_on_accept() {
        let resolver = fresh_resolver();
        assert_eq!(resolver.snapshot().seq, 0);
        let candidate_id = resolver
            .register_candidate("work-5".to_string(), vec![])
            .expect("register must succeed");
        let evidence = vec![make_deterministic_test_evidence("work-5")];
        resolver
            .accept_candidate(&candidate_id, true, &evidence, 0.8)
            .expect("accept must succeed");
        assert_eq!(resolver.snapshot().seq, 1, "seq must increment to 1");
    }

    #[test]
    fn is_valid_baseline_rejects_stale_hash() {
        let resolver = fresh_resolver();
        assert!(
            resolver.is_valid_baseline("abc123"),
            "correct hash must pass"
        );
        assert!(
            !resolver.is_valid_baseline("stale-hash"),
            "stale hash must fail"
        );
    }

    #[test]
    fn persist_and_load_roundtrip() {
        let resolver = fresh_resolver();
        // Register and accept a candidate so there is non-trivial state.
        let candidate_id = resolver
            .register_candidate("work-rt".to_string(), vec![])
            .expect("register must succeed");
        let evidence = vec![make_deterministic_test_evidence("work-rt")];
        resolver
            .accept_candidate(&candidate_id, true, &evidence, 0.88)
            .expect("accept must succeed");

        let dir = tempfile::tempdir().expect("tempdir must be created");
        let path = dir.path().join("accepted_state.json");

        resolver.persist(&path).expect("persist must succeed");

        let loaded =
            AcceptedStateResolver::load_or_create(&path, "abc123".to_string(), "rev-1".to_string())
                .expect("load_or_create must succeed for existing file");

        let orig = resolver.snapshot();
        let restored = loaded.snapshot();

        assert_eq!(orig.product_state_id, restored.product_state_id);
        assert_eq!(orig.seq, restored.seq);
        assert_eq!(
            orig.accepted_contributions.len(),
            restored.accepted_contributions.len()
        );
        assert_eq!(
            orig.pending_candidates.len(),
            restored.pending_candidates.len()
        );
        assert_eq!(orig.baseline_commit_hash, restored.baseline_commit_hash);
    }
}
