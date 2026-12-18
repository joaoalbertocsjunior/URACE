//! Ledger reconciliation: detect divergence between peer chains and track resolution.

use crate::ledger_signatures::SignedLedgerEntry;
use uuid::Uuid;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub enum ReconciliationStatus {
    Initiated,
    InProgress,
    Resolved,
    Conflict,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ReconciliationRecord {
    pub record_id: String,
    pub peer_a: String,
    pub peer_b: String,
    pub divergence_sequence: u64,
    pub status: ReconciliationStatus,
    pub resolution: Option<String>,
    pub initiated_at_ms: u64,
}

impl ReconciliationRecord {
    pub fn initiate(peer_a: &str, peer_b: &str, divergence_at: u64) -> Self {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Self {
            record_id: Uuid::now_v7().to_string(),
            peer_a: peer_a.to_owned(),
            peer_b: peer_b.to_owned(),
            divergence_sequence: divergence_at,
            status: ReconciliationStatus::Initiated,
            resolution: None,
            initiated_at_ms: now_ms,
        }
    }

    pub fn resolve(&mut self, resolution: &str) {
        self.status = ReconciliationStatus::Resolved;
        self.resolution = Some(resolution.to_owned());
    }

    pub fn mark_conflict(&mut self) {
        self.status = ReconciliationStatus::Conflict;
    }
}

/// Compare two chains and find the first divergence point (sequence number).
pub fn find_divergence(
    chain_a: &[SignedLedgerEntry],
    chain_b: &[SignedLedgerEntry],
) -> Option<u64> {
    for (a, b) in chain_a.iter().zip(chain_b.iter()) {
        if a.payload_digest != b.payload_digest || a.sequence != b.sequence {
            return Some(a.sequence);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// CHAIN-4 Wave 11: ReconciliationSession + ReconciliationCoordinator
// ---------------------------------------------------------------------------

/// Fine-grained status for the coordinator-based reconciliation protocol.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub enum ReconciliationSessionStatus {
    Initiated,
    DivergeFound,
    Resubmitting,
    Resolved,
    Failed,
}

/// A coordinator-managed reconciliation session between two peers.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ReconciliationSession {
    pub session_id: String,
    pub peer_a: String,
    pub peer_b: String,
    /// Entry ID (or Merkle root hex) where divergence was found.
    pub divergence_point: Option<String>,
    pub status: ReconciliationSessionStatus,
}

#[derive(Debug, PartialEq)]
pub enum ReconcileError {
    SessionNotFound,
    AlreadyResolved,
}

/// Coordinator that tracks active reconciliation sessions.
#[derive(Debug, Default)]
pub struct ReconciliationCoordinator {
    sessions: std::collections::HashMap<String, ReconciliationSession>,
}

impl ReconciliationCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a new reconciliation session between `peer_a` and `peer_b`.
    pub fn initiate(&mut self, peer_a: &str, peer_b: &str) -> ReconciliationSession {
        let session = ReconciliationSession {
            session_id: uuid::Uuid::now_v7().to_string(),
            peer_a: peer_a.to_owned(),
            peer_b: peer_b.to_owned(),
            divergence_point: None,
            status: ReconciliationSessionStatus::Initiated,
        };
        self.sessions.insert(session.session_id.clone(), session.clone());
        session
    }

    /// Compare two Merkle roots; if they differ, record the divergence and return `Some("diverged")`.
    /// Actual per-entry exchange is async and out of scope — this is the stub coordinator decision.
    pub fn find_divergence(
        &mut self,
        session_id: &str,
        merkle_root_a: &[u8; 32],
        merkle_root_b: &[u8; 32],
    ) -> Option<String> {
        if merkle_root_a == merkle_root_b {
            if let Some(session) = self.sessions.get_mut(session_id) {
                session.status = ReconciliationSessionStatus::Resolved;
            }
            return None;
        }
        // roots differ — record divergence
        let note = "diverged".to_owned();
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.divergence_point = Some(note.clone());
            session.status = ReconciliationSessionStatus::DivergeFound;
        }
        Some(note)
    }

    /// Record the resolution of a session.
    pub fn record_resolution(
        &mut self,
        session_id: &str,
        resolution_note: &str,
    ) -> Result<(), ReconcileError> {
        let session = self
            .sessions
            .get_mut(session_id)
            .ok_or(ReconcileError::SessionNotFound)?;
        if session.status == ReconciliationSessionStatus::Resolved {
            return Err(ReconcileError::AlreadyResolved);
        }
        session.status = ReconciliationSessionStatus::Resolved;
        session.divergence_point = Some(resolution_note.to_owned());
        Ok(())
    }

    pub fn get_session(&self, session_id: &str) -> Option<&ReconciliationSession> {
        self.sessions.get(session_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger_signatures::SignedLedgerEntry;
    use ed25519_dalek::SigningKey;
    use rand::rngs::OsRng;
    use sha2::Digest;

    fn build_chain(n: usize, key: &SigningKey) -> Vec<SignedLedgerEntry> {
        let mut entries = Vec::with_capacity(n);
        let mut prev_hash = "0".repeat(64);
        for i in 0..n {
            let payload = format!("payload-{}", i);
            let entry = SignedLedgerEntry::new(&prev_hash, payload.as_bytes(), i as u64, key);
            prev_hash =
                hex::encode(sha2::Sha256::digest(&serde_json::to_vec(&entry).unwrap()));
            entries.push(entry);
        }
        entries
    }

    #[test]
    fn test_reconciliation_initiate() {
        let rec = ReconciliationRecord::initiate("peer-a", "peer-b", 5);
        assert_eq!(rec.peer_a, "peer-a");
        assert_eq!(rec.peer_b, "peer-b");
        assert_eq!(rec.divergence_sequence, 5);
        assert_eq!(rec.status, ReconciliationStatus::Initiated);
        assert!(rec.resolution.is_none());

        let mut rec2 = rec.clone();
        rec2.resolve("adopt-chain-a");
        assert_eq!(rec2.status, ReconciliationStatus::Resolved);
        assert_eq!(rec2.resolution.as_deref(), Some("adopt-chain-a"));

        let mut rec3 = ReconciliationRecord::initiate("x", "y", 0);
        rec3.mark_conflict();
        assert_eq!(rec3.status, ReconciliationStatus::Conflict);
    }

    #[test]
    fn test_find_divergence_detects_mismatch() {
        let key = SigningKey::generate(&mut OsRng);
        let chain_a = build_chain(3, &key);
        // build chain_b identical for first two entries, then diverge
        let mut chain_b = chain_a[..2].to_vec();
        let diverged = SignedLedgerEntry::new(&"0".repeat(64), b"different-payload", 2, &key);
        chain_b.push(diverged);
        let result = find_divergence(&chain_a, &chain_b);
        assert_eq!(result, Some(2));
    }

    #[test]
    fn test_find_divergence_identical_chains() {
        let key = SigningKey::generate(&mut OsRng);
        let chain = build_chain(3, &key);
        assert_eq!(find_divergence(&chain, &chain), None);
    }

    // -----------------------------------------------------------------------
    // CHAIN-4 Wave 11: ReconciliationCoordinator
    // -----------------------------------------------------------------------

    fn dummy_root(seed: u8) -> [u8; 32] {
        [seed; 32]
    }

    #[test]
    fn test_coordinator_initiate() {
        let mut coord = ReconciliationCoordinator::new();
        let session = coord.initiate("peer-a", "peer-b");
        assert_eq!(session.peer_a, "peer-a");
        assert_eq!(session.peer_b, "peer-b");
        assert_eq!(session.status, ReconciliationSessionStatus::Initiated);
        assert!(session.divergence_point.is_none());
    }

    #[test]
    fn test_coordinator_find_divergence_when_roots_differ() {
        let mut coord = ReconciliationCoordinator::new();
        let session = coord.initiate("peer-a", "peer-b");
        let result = coord.find_divergence(&session.session_id, &dummy_root(1), &dummy_root(2));
        assert_eq!(result, Some("diverged".to_owned()));
        let updated = coord.get_session(&session.session_id).unwrap();
        assert_eq!(updated.status, ReconciliationSessionStatus::DivergeFound);
    }

    #[test]
    fn test_coordinator_no_divergence_when_roots_equal() {
        let mut coord = ReconciliationCoordinator::new();
        let session = coord.initiate("peer-a", "peer-b");
        let root = dummy_root(42);
        let result = coord.find_divergence(&session.session_id, &root, &root);
        assert_eq!(result, None);
        let updated = coord.get_session(&session.session_id).unwrap();
        assert_eq!(updated.status, ReconciliationSessionStatus::Resolved);
    }

    #[test]
    fn test_coordinator_record_resolution() {
        let mut coord = ReconciliationCoordinator::new();
        let session = coord.initiate("peer-a", "peer-b");
        // force a diverge first
        coord.find_divergence(&session.session_id, &dummy_root(1), &dummy_root(2));
        let result = coord.record_resolution(&session.session_id, "adopt-chain-a");
        assert!(result.is_ok());
        let updated = coord.get_session(&session.session_id).unwrap();
        assert_eq!(updated.status, ReconciliationSessionStatus::Resolved);
        assert_eq!(updated.divergence_point.as_deref(), Some("adopt-chain-a"));
    }

    #[test]
    fn test_coordinator_session_not_found_error() {
        let mut coord = ReconciliationCoordinator::new();
        let result = coord.record_resolution("no-such-session", "note");
        assert_eq!(result, Err(ReconcileError::SessionNotFound));
    }
}
