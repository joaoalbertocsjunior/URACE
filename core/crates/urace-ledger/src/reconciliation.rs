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
}
