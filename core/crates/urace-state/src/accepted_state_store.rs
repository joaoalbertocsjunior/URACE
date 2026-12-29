//! `AcceptedStateStore` — file-backed persistence wrapper around `AcceptedStateResolver`.
//!
//! Writes are atomic (write to `.tmp` then rename). On open, detects obvious tampering
//! when seq is advanced but accepted_contributions were wiped.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use urace_ledger::acceptance_reward::AcceptanceRewardEngine;
use urace_qualification::evidence_admissibility::EvidenceRecord;

use crate::accepted_state::{AcceptedProductState, AcceptedStateError, AcceptedStateResolver};

// ── Error ─────────────────────────────────────────────────────────────────────

#[derive(Debug, thiserror::Error)]
pub enum StateStoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialisation error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("tamper detected: seq in file is {got_seq} but contributions list is empty (expected seq <= 1)")]
    TamperDetected { expected_seq: u64, got_seq: u64 },
    #[error("accepted state error: {0}")]
    AcceptedState(#[from] AcceptedStateError),
}

// ── Store ─────────────────────────────────────────────────────────────────────

pub struct AcceptedStateStore {
    resolver: AcceptedStateResolver,
    path: PathBuf,
    reward_engine: Option<Arc<AcceptanceRewardEngine>>,
}

impl std::fmt::Debug for AcceptedStateStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcceptedStateStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl AcceptedStateStore {
    /// Open or create the state store at `path`.
    ///
    /// If `path` exists the state is loaded and a tamper check is applied:
    /// a non-zero seq with an empty contributions list (seq > 1) signals that
    /// contributions were wiped while the counter was not reset.
    pub fn open(path: &Path) -> Result<Self, StateStoreError> {
        let (state, needs_persist) = if path.exists() {
            let raw = std::fs::read_to_string(path)?;
            let state: AcceptedProductState = serde_json::from_str(&raw)?;

            // Tamper check: seq advanced but contributions list wiped.
            if state.seq > 0 && state.accepted_contributions.is_empty() && state.seq > 1 {
                return Err(StateStoreError::TamperDetected {
                    expected_seq: 0,
                    got_seq: state.seq,
                });
            }

            (state, false)
        } else {
            let fresh = AcceptedProductState {
                product_state_id: uuid::Uuid::now_v7().to_string(),
                baseline_commit_hash: "genesis".to_string(),
                active_intent_revision: "v0".to_string(),
                accepted_contributions: Vec::new(),
                pending_candidates: Vec::new(),
                last_updated_secs: 0,
                seq: 0,
            };
            (fresh, true)
        };

        let resolver = AcceptedStateResolver::new(state);
        let store = Self {
            resolver,
            path: path.to_path_buf(),
            reward_engine: None,
        };

        if needs_persist {
            store.persist()?;
        }

        Ok(store)
    }

    /// Open or create the state store with a reward engine attached.
    pub fn with_reward_engine(
        path: impl AsRef<Path>,
        engine: Arc<AcceptanceRewardEngine>,
    ) -> Result<Self, StateStoreError> {
        let mut store = Self::open(path.as_ref())?;
        store.reward_engine = Some(engine);
        Ok(store)
    }

    /// Register a new pending candidate and persist.
    pub fn register_candidate(
        &self,
        work_id: String,
        evidence_ids: Vec<String>,
    ) -> Result<String, AcceptedStateError> {
        let id = self.resolver.register_candidate(work_id, evidence_ids)?;
        self.persist()
            .map_err(|e| AcceptedStateError::Io(e.to_string()))?;
        Ok(id)
    }

    /// Accept a pending candidate, persist, and return the new state.
    pub fn accept_candidate(
        &self,
        candidate_id: &str,
        quality_gate_passed: bool,
        evidence_records: &[EvidenceRecord],
        quality_score: f64,
        peer_id: Option<&str>,
        baseline_score: f64,
    ) -> Result<AcceptedProductState, AcceptedStateError> {
        let new_state = self.resolver.accept_candidate(
            candidate_id,
            quality_gate_passed,
            evidence_records,
            quality_score,
        )?;
        self.persist()
            .map_err(|e| AcceptedStateError::Io(e.to_string()))?;

        if let Some(engine) = &self.reward_engine {
            let pid = peer_id.unwrap_or("local");
            let work_id = new_state
                .accepted_contributions
                .last()
                .map(|c| c.work_id.as_str())
                .unwrap_or(candidate_id);
            if let Err(e) = engine.reward_acceptance(pid, quality_score, baseline_score, work_id) {
                tracing::warn!(peer_id = pid, work_id, error = %e, "acceptance reward failed — continuing");
            }
        }

        Ok(new_state)
    }

    /// Return a snapshot of the current accepted state.
    pub fn snapshot(&self) -> AcceptedProductState {
        self.resolver.snapshot()
    }

    /// Remove pending candidates older than `max_age_secs`. Persists on any removal.
    pub fn gc_stale_candidates(&self, max_age_secs: u64) -> Result<usize, StateStoreError> {
        let removed = self.resolver.gc_stale_candidates(max_age_secs);
        if removed > 0 {
            self.persist()?;
        }
        Ok(removed)
    }

    // ── Private helpers ───────────────────────────────────────────────────────

    /// Atomic write: serialize to `{path}.tmp` then rename to `path`.
    fn persist(&self) -> Result<(), StateStoreError> {
        let state = self.resolver.snapshot();
        let json = serde_json::to_string_pretty(&state)?;

        // Ensure parent directory exists.
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let tmp_path = self.path.with_extension("json.tmp");
        std::fs::write(&tmp_path, &json)?;
        std::fs::rename(&tmp_path, &self.path)?;
        Ok(())
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};

    fn make_deterministic_test_evidence(work_id: &str) -> EvidenceRecord {
        let payload = format!("deterministic-test-payload-{work_id}");
        let hash = hex::encode(Sha256::digest(payload.as_bytes()));
        EvidenceRecord::new(work_id, SourceType::DeterministicTest, hash, 0)
    }

    #[test]
    fn open_creates_fresh_state_when_absent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.json");

        let store = AcceptedStateStore::open(&path).expect("open must succeed");
        assert_eq!(store.snapshot().seq, 0, "fresh state must have seq==0");
    }

    #[test]
    fn accept_persists_to_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.json");
        let store = AcceptedStateStore::open(&path).expect("open");

        // Register then accept a candidate.
        let cid = store
            .register_candidate("work-1".to_string(), vec![])
            .expect("register");
        let evidence = vec![make_deterministic_test_evidence("work-1")];
        let snap = store
            .accept_candidate(&cid, true, &evidence, 0.9, None, 0.0)
            .expect("accept");

        assert_eq!(snap.seq, 1, "seq must be 1 after accept");

        // Verify file on disk contains seq==1.
        let raw = std::fs::read_to_string(&path).expect("file must exist");
        let on_disk: AcceptedProductState = serde_json::from_str(&raw).expect("valid json");
        assert_eq!(on_disk.seq, 1, "persisted seq must be 1");
    }

    #[test]
    fn reload_restores_exact_state() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.json");

        // First open + accept.
        let cid = {
            let store = AcceptedStateStore::open(&path).expect("open");
            let cid = store
                .register_candidate("work-reload".to_string(), vec![])
                .expect("register");
            let evidence = vec![make_deterministic_test_evidence("work-reload")];
            store
                .accept_candidate(&cid, true, &evidence, 0.88, None, 0.0)
                .expect("accept");
            store.snapshot().product_state_id
        };

        // Re-open from same path.
        let store2 = AcceptedStateStore::open(&path).expect("reload");
        let snap = store2.snapshot();

        assert_eq!(snap.seq, 1, "seq must survive reload");
        assert_eq!(
            snap.product_state_id, cid,
            "product_state_id must survive reload"
        );
        assert_eq!(
            snap.baseline_commit_hash, "genesis",
            "baseline_commit_hash must survive reload"
        );
    }

    #[test]
    fn tamper_detected_on_wiped_contributions() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.json");

        // Write a tampered file: seq=5 but empty accepted_contributions.
        let tampered = AcceptedProductState {
            product_state_id: uuid::Uuid::now_v7().to_string(),
            baseline_commit_hash: "abc".to_string(),
            active_intent_revision: "v0".to_string(),
            accepted_contributions: Vec::new(), // wiped
            pending_candidates: Vec::new(),
            last_updated_secs: 0,
            seq: 5,
        };
        let json = serde_json::to_string_pretty(&tampered).expect("serialize");
        std::fs::write(&path, json).expect("write");

        let err = AcceptedStateStore::open(&path).expect_err("must detect tamper");
        assert!(
            matches!(err, StateStoreError::TamperDetected { got_seq: 5, .. }),
            "expected TamperDetected with got_seq=5, got: {err}"
        );
    }

    #[test]
    fn atomic_write_leaves_no_tmp_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.json");
        let _store = AcceptedStateStore::open(&path).expect("open");

        // After open, the .tmp file must not exist.
        let tmp_path = path.with_extension("json.tmp");
        assert!(!tmp_path.exists(), ".tmp file must not exist after persist");
    }

    #[test]
    fn register_candidate_persists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.json");

        let _cid = {
            let store = AcceptedStateStore::open(&path).expect("open");
            store
                .register_candidate("work-reg".to_string(), vec!["ev-1".to_string()])
                .expect("register")
        };

        // Reload and check pending_candidates.
        let store2 = AcceptedStateStore::open(&path).expect("reload");
        assert_eq!(
            store2.snapshot().pending_candidates.len(),
            1,
            "pending_candidates must survive reload"
        );
    }
}
