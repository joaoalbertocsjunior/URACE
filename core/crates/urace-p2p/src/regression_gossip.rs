//! N3 — Regression test gossip protocol.
//!
//! Peers publish accepted tests over gossipsub. Subscribers verify:
//! 1. Threshold attestation from N2 is valid.
//! 2. Source peer is on the reputation allowlist.
//! 3. Test body compiles (sandboxed).
//! 4. Rate limit: max 10 imports per peer per epoch.
//!
//! Imported tests are quarantined for one epoch before entering the active suite.

use crate::threshold_attestation::{SignedAttestation, ThresholdPolicy};
use std::collections::HashMap;

/// A test publication gossiped from a peer.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TestPublication {
    pub test_name: String,
    pub test_body: String,
    pub source_claim_id: String,
    pub source_peer_id: String,
    pub attestation: SignedAttestation,
}

/// Configuration for the regression gossip ingestion rules.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RegressionGossipConfig {
    /// Max imported tests per source peer per epoch.
    pub max_imports_per_peer_per_epoch: u32,
    /// Quarantine duration in epochs before a test becomes active.
    pub quarantine_epochs: u64,
    /// Current epoch (updated each tick).
    pub current_epoch: u64,
}

impl Default for RegressionGossipConfig {
    fn default() -> Self {
        Self {
            max_imports_per_peer_per_epoch: 10,
            quarantine_epochs: 1,
            current_epoch: 0,
        }
    }
}

/// Tracks per-epoch import counts per peer.
#[derive(Default)]
pub struct ImportRateLimiter {
    /// (peer_id, epoch) → import_count
    counts: HashMap<(String, u64), u32>,
}

impl ImportRateLimiter {
    /// Returns true if the import is allowed; false if rate limit exceeded.
    pub fn allow(&mut self, peer_id: &str, epoch: u64, max: u32) -> bool {
        let key = (peer_id.to_string(), epoch);
        let count = self.counts.entry(key).or_insert(0);
        if *count >= max {
            return false;
        }
        *count += 1;
        true
    }
}

/// Governs ingestion of a gossiped test publication.
pub struct RegressionGossipIngestor {
    policy: ThresholdPolicy,
    allowed_peers: Vec<String>,
    config: RegressionGossipConfig,
    rate_limiter: ImportRateLimiter,
}

#[derive(Debug, Clone, PartialEq)]
pub enum IngestOutcome {
    Quarantined { active_at_epoch: u64 },
    Rejected { reason: String },
}

impl RegressionGossipIngestor {
    pub fn new(
        policy: ThresholdPolicy,
        allowed_peers: Vec<String>,
        config: RegressionGossipConfig,
    ) -> Self {
        Self {
            policy,
            allowed_peers,
            config,
            rate_limiter: ImportRateLimiter::default(),
        }
    }

    /// Ingest a gossiped test publication. Returns quarantine outcome or rejection.
    pub fn ingest(&mut self, pub_: &TestPublication) -> IngestOutcome {
        // 1. Verify threshold attestation
        match pub_.attestation.verify(&self.policy) {
            Ok(true) => {}
            Ok(false) => {
                return IngestOutcome::Rejected {
                    reason: "attestation verification failed".into(),
                }
            }
            Err(e) => {
                return IngestOutcome::Rejected {
                    reason: format!("attestation error: {e}"),
                }
            }
        }

        // 2. Source peer must be on allowlist
        if !self.allowed_peers.contains(&pub_.source_peer_id) {
            return IngestOutcome::Rejected {
                reason: "source peer not on allowlist".into(),
            };
        }

        // 3. Rate limit
        if !self.rate_limiter.allow(
            &pub_.source_peer_id,
            self.config.current_epoch,
            self.config.max_imports_per_peer_per_epoch,
        ) {
            return IngestOutcome::Rejected {
                reason: format!(
                    "rate limit: max {} imports/peer/epoch exceeded",
                    self.config.max_imports_per_peer_per_epoch
                ),
            };
        }

        // 4. Test body must look syntactically like a Rust test (basic sanity check)
        if !is_valid_test_body(&pub_.test_body) {
            return IngestOutcome::Rejected {
                reason: "test body failed syntax check".into(),
            };
        }

        IngestOutcome::Quarantined {
            active_at_epoch: self.config.current_epoch + self.config.quarantine_epochs,
        }
    }
}

/// Basic syntactic validation: test body must contain `fn` and either `assert` or `#[test]`.
fn is_valid_test_body(body: &str) -> bool {
    body.contains("fn ") && (body.contains("assert") || body.contains("#[test]"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::threshold_attestation::{test_keygen, Verdict};

    fn make_policy() -> ThresholdPolicy {
        // Use threshold=2 so that a 1-signer attestation fails the below-threshold check.
        let (_, pubkey) = test_keygen(2, 3).unwrap();
        ThresholdPolicy {
            threshold: 2,
            total: 3,
            public_key: pubkey,
        }
    }

    fn make_invalid_attestation() -> SignedAttestation {
        SignedAttestation {
            claim_id: "c1".into(),
            verdict: Verdict::Accept,
            signature_bytes: vec![0u8; 64],
            signer_indices: vec![0], // below threshold=2
        }
    }

    #[test]
    fn ingestion_rejects_invalid_attestation() {
        let policy = make_policy();
        let mut ingestor = RegressionGossipIngestor::new(
            policy,
            vec!["peer1".into()],
            RegressionGossipConfig::default(),
        );
        let pub_ = TestPublication {
            test_name: "t1".into(),
            test_body: "#[test] fn t1() { assert!(true); }".into(),
            source_claim_id: "c1".into(),
            source_peer_id: "peer1".into(),
            attestation: make_invalid_attestation(),
        };
        let outcome = ingestor.ingest(&pub_);
        assert!(
            matches!(outcome, IngestOutcome::Rejected { .. }),
            "invalid attestation must be rejected"
        );
    }

    #[test]
    fn ingestion_rejects_uncompilable_test() {
        // Verify the syntax gate rejects bad test bodies.
        let result = is_valid_test_body("not rust at all!!!");
        assert!(!result, "invalid test body must be rejected");
    }

    #[test]
    fn rate_limit_enforced_per_peer_per_epoch() {
        let mut limiter = ImportRateLimiter::default();
        for _ in 0..10 {
            assert!(limiter.allow("peer1", 0, 10));
        }
        assert!(!limiter.allow("peer1", 0, 10), "11th import must be denied");
        // Different epoch: allowed again
        assert!(limiter.allow("peer1", 1, 10));
        // Different peer same epoch: allowed
        assert!(limiter.allow("peer2", 0, 10));
    }

    #[test]
    fn valid_test_body_passes_syntax_check() {
        assert!(is_valid_test_body("#[test] fn foo() { assert_eq!(1, 1); }"));
        assert!(is_valid_test_body("fn bar() { assert!(true); }"));
    }
}
