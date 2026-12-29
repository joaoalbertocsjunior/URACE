//! Artifact economic attribution with duplicate-content detection.
//!
//! Before economic credit is issued for an accepted artifact, its content digest
//! is checked against this ledger. If the digest was already attributed to a
//! prior contributor, `AlreadyAttributed` is returned and no credit is issued.

use std::collections::HashMap;
use thiserror::Error;

/// A single attribution record for one accepted artifact.
#[derive(Debug, Clone)]
pub struct ArtifactAttributionRecord {
    /// Artifact ID (capability ID or artifact name).
    pub artifact_id: String,
    /// Contributor peer ID.
    pub contributor: String,
    /// SHA-256 content digest of the artifact payload (32 raw bytes).
    pub content_digest: [u8; 32],
    /// Epoch at which the artifact was accepted.
    pub acceptance_epoch: u64,
}

#[derive(Debug, Error)]
pub enum AttributionError {
    #[error("artifact with digest {digest_hex} already attributed to contributor {original_contributor} at epoch {original_epoch}")]
    AlreadyAttributed {
        digest_hex: String,
        original_contributor: String,
        original_epoch: u64,
    },
}

/// In-memory ledger of content-addressed artifact attributions.
///
/// Duplicate-content detection: if `already_attributed(digest)` is true, no new
/// credit should be issued for content with that digest.
#[derive(Debug, Default)]
pub struct ArtifactAttributionLedger {
    /// digest hex → (contributor, epoch)
    attributed: HashMap<String, (String, u64)>,
}

impl ArtifactAttributionLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a new attribution. Returns `Err(AlreadyAttributed)` if the content
    /// digest has already been attributed to any contributor.
    pub fn record(&mut self, rec: ArtifactAttributionRecord) -> Result<(), AttributionError> {
        let digest_hex = hex::encode(rec.content_digest);
        if let Some((original_contributor, original_epoch)) = self.attributed.get(&digest_hex) {
            return Err(AttributionError::AlreadyAttributed {
                digest_hex,
                original_contributor: original_contributor.clone(),
                original_epoch: *original_epoch,
            });
        }
        self.attributed
            .insert(digest_hex, (rec.contributor, rec.acceptance_epoch));
        Ok(())
    }

    /// Returns `true` if `digest` has already been attributed to any contributor.
    pub fn already_attributed(&self, digest: &[u8; 32]) -> bool {
        self.attributed.contains_key(&hex::encode(digest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(byte: u8) -> [u8; 32] {
        [byte; 32]
    }

    fn rec(
        artifact_id: &str,
        contributor: &str,
        digest: [u8; 32],
        epoch: u64,
    ) -> ArtifactAttributionRecord {
        ArtifactAttributionRecord {
            artifact_id: artifact_id.to_owned(),
            contributor: contributor.to_owned(),
            content_digest: digest,
            acceptance_epoch: epoch,
        }
    }

    #[test]
    fn test_record_new_attribution_accepted() {
        let mut ledger = ArtifactAttributionLedger::new();
        assert!(ledger
            .record(rec("cap-1", "alice", digest(0xAA), 1))
            .is_ok());
    }

    #[test]
    fn test_duplicate_digest_rejected() {
        let mut ledger = ArtifactAttributionLedger::new();
        ledger
            .record(rec("cap-1", "alice", digest(0xBB), 1))
            .unwrap();
        let err = ledger
            .record(rec("cap-2", "bob", digest(0xBB), 2))
            .unwrap_err();
        assert!(
            matches!(err, AttributionError::AlreadyAttributed { ref original_contributor, .. }
                if original_contributor == "alice"),
            "duplicate digest must report original contributor"
        );
    }

    #[test]
    fn test_different_digests_both_accepted() {
        let mut ledger = ArtifactAttributionLedger::new();
        ledger
            .record(rec("cap-1", "alice", digest(0x01), 1))
            .unwrap();
        ledger.record(rec("cap-2", "bob", digest(0x02), 2)).unwrap();
        assert!(ledger.already_attributed(&digest(0x01)));
        assert!(ledger.already_attributed(&digest(0x02)));
    }

    #[test]
    fn test_already_attributed_false_for_new_digest() {
        let ledger = ArtifactAttributionLedger::new();
        assert!(!ledger.already_attributed(&digest(0xFF)));
    }

    #[test]
    fn test_already_attributed_true_after_record() {
        let mut ledger = ArtifactAttributionLedger::new();
        ledger
            .record(rec("cap-3", "carol", digest(0xCC), 5))
            .unwrap();
        assert!(ledger.already_attributed(&digest(0xCC)));
    }

    /// SCEN-3 (Wave 12 — TST-ADV): Double-credit attempt must be rejected.
    ///
    /// An adversary records artifact digest D for contributor A (epoch 1), then
    /// attempts to record the same digest D again for contributor B (epoch 2).
    /// The second record must return `AlreadyAttributed` so no double credit is issued.
    ///
    /// Note: SCEN-3 is placed here (urace-ledger::artifact_attribution) rather than in
    /// urace-authority::adversarial_tests because urace-ledger depends on urace-authority
    /// at compile time, so a reverse dev-dependency would create a cycle.
    #[test]
    fn scen_3_double_credit_attempt_rejected() {
        let mut ledger = ArtifactAttributionLedger::new();
        let shared_digest = digest(0xDE); // artifact digest D

        // First attribution — legitimate.
        ledger
            .record(rec("artifact-D", "contributor-A", shared_digest, 1))
            .expect("SCEN-3: first attribution must succeed");

        // Second attribution with the same digest — must be rejected.
        let err = ledger
            .record(rec("artifact-D-clone", "contributor-B", shared_digest, 2))
            .expect_err("SCEN-3: double-credit attempt must return AlreadyAttributed");

        assert!(
            matches!(err, AttributionError::AlreadyAttributed { .. }),
            "SCEN-3: error must be AlreadyAttributed, got {err:?}"
        );
    }
}
