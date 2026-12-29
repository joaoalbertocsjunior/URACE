//! C7 — on-ledger registry of forks that passed a URACE conformance run.
//!
//! The registry is a pure, deterministic ledger primitive owned by
//! `urace-governance`. It takes *opaque* fork identifiers and conformance
//! report digests — it deliberately does **not** depend on `urace-conformance`
//! so the governance layer can observe, cite, and revoke conformance claims
//! without pulling in the harness runtime.
//!
//! # Lifecycle
//! 1. A peer runs `urace conformance run` against the standard vector sets
//!    and submits a [`ConformanceCertificate`] containing the fork id, the
//!    report digest, and `overall_green`.
//! 2. [`ConformanceRegistry::certify`] records the certificate and awards the
//!    fork a rep bonus of [`CERTIFICATION_REP_BONUS`] basis points.
//! 3. Any peer may later submit a [`RegressionReport`] naming failing vector
//!    ids. On [`ConformanceRegistry::confirm_regression`] the fork is
//!    de-certified, its rep bonus reversed, and the reporter is granted the
//!    [`REGRESSION_BOUNTY_UCR`] UCR bounty.
//!
//! # Invariants
//! - A fork cannot be certified twice without revocation in between.
//! - De-certification is monotonic within one (`fork_id`, `cert_epoch`) pair:
//!   once revoked, the same certificate cannot be re-certified. The fork may
//!   obtain a *new* certificate by running conformance again.
//! - Certificates and regressions are append-only; the ledger records every
//!   state transition for audit.
//! - `overall_green == false` certificates are rejected at submit time.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Opaque fork identifier — typically a release-branch commit hash prefix.
pub type ForkId = String;

/// Opaque identifier of a specific conformance run (digest of its report).
pub type ReportDigest = String;

/// Rep bonus awarded on certification, in basis points (100 bp = 1%).
pub const CERTIFICATION_REP_BONUS: u32 = 100;

/// Bounty awarded to the first confirmed regression reporter (UCR units).
pub const REGRESSION_BOUNTY_UCR: u64 = 10;

/// Certificate submitted by a peer attesting that `fork_id` passed conformance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConformanceCertificate {
    /// Fork being certified.
    pub fork_id: ForkId,
    /// Digest of the conformance run report (usually SHA-256 hex).
    pub report_digest: ReportDigest,
    /// Epoch at which the run completed.
    pub certified_at_epoch: u64,
    /// Names of the vector sets covered.
    pub vector_sets: Vec<String>,
    /// Whether the run was end-to-end green.
    pub overall_green: bool,
}

/// Regression report submitted by a peer against a live certificate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegressionReport {
    /// Fork the report is filed against.
    pub fork_id: ForkId,
    /// Digest of the certificate the report challenges.
    pub cert_digest: ReportDigest,
    /// Non-empty list of vector ids that regressed.
    pub failing_vector_ids: Vec<String>,
    /// Peer id of the reporter (recipient of the bounty on confirmation).
    pub reporter: String,
    /// Epoch at which the report was filed.
    pub filed_at_epoch: u64,
}

/// Ledger record written on every registry state transition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum RegistryEvent {
    /// A fork was certified.
    Certified {
        /// Fork that was certified.
        fork_id: ForkId,
        /// Digest of the certificate.
        cert_digest: ReportDigest,
        /// Rep bonus awarded in basis points.
        rep_bonus_bp: u32,
        /// Epoch of certification.
        epoch: u64,
    },
    /// A previously-certified fork had its certificate revoked after a
    /// confirmed regression report.
    Revoked {
        /// Fork that lost its certification.
        fork_id: ForkId,
        /// Digest of the revoked certificate.
        cert_digest: ReportDigest,
        /// Reporter who filed the winning regression report.
        reporter: String,
        /// Bounty awarded to the reporter in UCR units.
        bounty_ucr: u64,
        /// Epoch of revocation.
        epoch: u64,
    },
}

/// Current standing of a fork in the registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForkStanding {
    /// Latest certificate (whether currently live or revoked).
    pub certificate: ConformanceCertificate,
    /// Whether the certificate is still live.
    pub is_certified: bool,
}

/// Errors surfaced by the registry.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RegistryError {
    /// Certificate `overall_green` was false — only passing runs are accepted.
    #[error("certificate rejected: overall_green must be true")]
    NotGreen,
    /// Fork is already certified and has not been revoked.
    #[error("fork `{0}` already has a live certificate")]
    AlreadyCertified(ForkId),
    /// Regression report cites a certificate that no longer matches the
    /// registry's view (digest mismatch or fork never certified).
    #[error("unknown certificate for fork `{0}`")]
    UnknownCertificate(ForkId),
    /// Regression report cites a certificate that was already revoked.
    #[error("certificate for fork `{0}` already revoked")]
    AlreadyRevoked(ForkId),
    /// Regression report `failing_vector_ids` must be non-empty.
    #[error("regression report must list at least one failing vector id")]
    EmptyRegression,
}

/// In-memory registry of conformance certificates.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConformanceRegistry {
    /// Latest-known standing per fork.
    standings: BTreeMap<ForkId, ForkStanding>,
    /// Append-only event log.
    events: Vec<RegistryEvent>,
}

impl ConformanceRegistry {
    /// Construct an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a new conformance certificate and award its rep bonus.
    ///
    /// Returns the rep bonus (in basis points) that should be credited to the
    /// fork's attributed rep ledger by the caller.
    pub fn certify(&mut self, cert: ConformanceCertificate) -> Result<u32, RegistryError> {
        if !cert.overall_green {
            return Err(RegistryError::NotGreen);
        }
        if let Some(standing) = self.standings.get(&cert.fork_id) {
            if standing.is_certified {
                return Err(RegistryError::AlreadyCertified(cert.fork_id.clone()));
            }
        }
        let digest = cert.report_digest.clone();
        let epoch = cert.certified_at_epoch;
        let fork_id = cert.fork_id.clone();
        self.standings.insert(
            fork_id.clone(),
            ForkStanding {
                certificate: cert,
                is_certified: true,
            },
        );
        self.events.push(RegistryEvent::Certified {
            fork_id,
            cert_digest: digest,
            rep_bonus_bp: CERTIFICATION_REP_BONUS,
            epoch,
        });
        Ok(CERTIFICATION_REP_BONUS)
    }

    /// Confirm a [`RegressionReport`] and revoke the matching certificate.
    ///
    /// Returns `(rep_bonus_reverted_bp, bounty_ucr)` — the caller is
    /// responsible for applying both deltas on the rep and token ledgers.
    pub fn confirm_regression(
        &mut self,
        report: RegressionReport,
    ) -> Result<(u32, u64), RegistryError> {
        if report.failing_vector_ids.is_empty() {
            return Err(RegistryError::EmptyRegression);
        }
        let standing = self
            .standings
            .get_mut(&report.fork_id)
            .ok_or_else(|| RegistryError::UnknownCertificate(report.fork_id.clone()))?;
        if standing.certificate.report_digest != report.cert_digest {
            return Err(RegistryError::UnknownCertificate(report.fork_id.clone()));
        }
        if !standing.is_certified {
            return Err(RegistryError::AlreadyRevoked(report.fork_id.clone()));
        }
        standing.is_certified = false;
        self.events.push(RegistryEvent::Revoked {
            fork_id: report.fork_id,
            cert_digest: report.cert_digest,
            reporter: report.reporter,
            bounty_ucr: REGRESSION_BOUNTY_UCR,
            epoch: report.filed_at_epoch,
        });
        Ok((CERTIFICATION_REP_BONUS, REGRESSION_BOUNTY_UCR))
    }

    /// Read-only view of the current standing for a fork.
    pub fn standing(&self, fork_id: &str) -> Option<&ForkStanding> {
        self.standings.get(fork_id)
    }

    /// Iterate every fork with a *live* certificate.
    pub fn certified_forks(&self) -> impl Iterator<Item = &ForkStanding> {
        self.standings.values().filter(|s| s.is_certified)
    }

    /// Append-only event log (newest last).
    pub fn events(&self) -> &[RegistryEvent] {
        &self.events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn green_cert(fork: &str, digest: &str, epoch: u64) -> ConformanceCertificate {
        ConformanceCertificate {
            fork_id: fork.into(),
            report_digest: digest.into(),
            certified_at_epoch: epoch,
            vector_sets: vec!["authority".into(), "delegation".into()],
            overall_green: true,
        }
    }

    #[test]
    fn c7_certify_awards_rep_bonus_and_logs_event() {
        let mut reg = ConformanceRegistry::new();
        let bp = reg.certify(green_cert("fork-a", "d1", 10)).unwrap();
        assert_eq!(bp, CERTIFICATION_REP_BONUS);
        assert_eq!(reg.events().len(), 1);
        match &reg.events()[0] {
            RegistryEvent::Certified {
                fork_id,
                rep_bonus_bp,
                ..
            } => {
                assert_eq!(fork_id, "fork-a");
                assert_eq!(*rep_bonus_bp, CERTIFICATION_REP_BONUS);
            }
            e => panic!("unexpected event: {e:?}"),
        }
    }

    #[test]
    fn c7_certify_rejects_non_green_cert() {
        let mut reg = ConformanceRegistry::new();
        let mut c = green_cert("fork-a", "d1", 0);
        c.overall_green = false;
        assert_eq!(reg.certify(c), Err(RegistryError::NotGreen));
    }

    #[test]
    fn c7_certify_rejects_double_certification() {
        let mut reg = ConformanceRegistry::new();
        reg.certify(green_cert("fork-a", "d1", 1)).unwrap();
        let err = reg.certify(green_cert("fork-a", "d2", 2)).unwrap_err();
        assert_eq!(err, RegistryError::AlreadyCertified("fork-a".into()));
    }

    #[test]
    fn c7_confirm_regression_revokes_and_awards_bounty() {
        let mut reg = ConformanceRegistry::new();
        reg.certify(green_cert("fork-a", "d1", 1)).unwrap();
        let (rep_bp, bounty) = reg
            .confirm_regression(RegressionReport {
                fork_id: "fork-a".into(),
                cert_digest: "d1".into(),
                failing_vector_ids: vec!["authority.reserved.1".into()],
                reporter: "peer-x".into(),
                filed_at_epoch: 5,
            })
            .unwrap();
        assert_eq!(rep_bp, CERTIFICATION_REP_BONUS);
        assert_eq!(bounty, REGRESSION_BOUNTY_UCR);
        assert!(!reg.standing("fork-a").unwrap().is_certified);
    }

    #[test]
    fn c7_confirm_regression_rejects_empty_vector_list() {
        let mut reg = ConformanceRegistry::new();
        reg.certify(green_cert("fork-a", "d1", 1)).unwrap();
        let err = reg
            .confirm_regression(RegressionReport {
                fork_id: "fork-a".into(),
                cert_digest: "d1".into(),
                failing_vector_ids: vec![],
                reporter: "peer-x".into(),
                filed_at_epoch: 2,
            })
            .unwrap_err();
        assert_eq!(err, RegistryError::EmptyRegression);
    }

    #[test]
    fn c7_confirm_regression_rejects_unknown_fork() {
        let mut reg = ConformanceRegistry::new();
        let err = reg
            .confirm_regression(RegressionReport {
                fork_id: "fork-ghost".into(),
                cert_digest: "d1".into(),
                failing_vector_ids: vec!["x".into()],
                reporter: "peer".into(),
                filed_at_epoch: 1,
            })
            .unwrap_err();
        assert_eq!(err, RegistryError::UnknownCertificate("fork-ghost".into()));
    }

    #[test]
    fn c7_confirm_regression_rejects_digest_mismatch() {
        let mut reg = ConformanceRegistry::new();
        reg.certify(green_cert("fork-a", "d1", 1)).unwrap();
        let err = reg
            .confirm_regression(RegressionReport {
                fork_id: "fork-a".into(),
                cert_digest: "d-wrong".into(),
                failing_vector_ids: vec!["x".into()],
                reporter: "peer".into(),
                filed_at_epoch: 2,
            })
            .unwrap_err();
        assert_eq!(err, RegistryError::UnknownCertificate("fork-a".into()));
    }

    #[test]
    fn c7_confirm_regression_rejects_already_revoked() {
        let mut reg = ConformanceRegistry::new();
        reg.certify(green_cert("fork-a", "d1", 1)).unwrap();
        let report = RegressionReport {
            fork_id: "fork-a".into(),
            cert_digest: "d1".into(),
            failing_vector_ids: vec!["x".into()],
            reporter: "peer".into(),
            filed_at_epoch: 2,
        };
        reg.confirm_regression(report.clone()).unwrap();
        let err = reg.confirm_regression(report).unwrap_err();
        assert_eq!(err, RegistryError::AlreadyRevoked("fork-a".into()));
    }

    #[test]
    fn c7_recertify_after_revocation_allowed() {
        let mut reg = ConformanceRegistry::new();
        reg.certify(green_cert("fork-a", "d1", 1)).unwrap();
        reg.confirm_regression(RegressionReport {
            fork_id: "fork-a".into(),
            cert_digest: "d1".into(),
            failing_vector_ids: vec!["x".into()],
            reporter: "p".into(),
            filed_at_epoch: 2,
        })
        .unwrap();
        // A fresh run with a new digest may re-certify.
        let bp = reg.certify(green_cert("fork-a", "d2", 3)).unwrap();
        assert_eq!(bp, CERTIFICATION_REP_BONUS);
        assert!(reg.standing("fork-a").unwrap().is_certified);
    }

    #[test]
    fn c7_certified_forks_filters_revoked() {
        let mut reg = ConformanceRegistry::new();
        reg.certify(green_cert("fork-a", "d1", 1)).unwrap();
        reg.certify(green_cert("fork-b", "d2", 1)).unwrap();
        reg.confirm_regression(RegressionReport {
            fork_id: "fork-b".into(),
            cert_digest: "d2".into(),
            failing_vector_ids: vec!["x".into()],
            reporter: "p".into(),
            filed_at_epoch: 2,
        })
        .unwrap();
        let live: Vec<&str> = reg
            .certified_forks()
            .map(|s| s.certificate.fork_id.as_str())
            .collect();
        assert_eq!(live, vec!["fork-a"]);
    }

    #[test]
    fn c7_event_log_order_preserved() {
        let mut reg = ConformanceRegistry::new();
        reg.certify(green_cert("fork-a", "d1", 1)).unwrap();
        reg.certify(green_cert("fork-b", "d2", 2)).unwrap();
        reg.confirm_regression(RegressionReport {
            fork_id: "fork-a".into(),
            cert_digest: "d1".into(),
            failing_vector_ids: vec!["x".into()],
            reporter: "p".into(),
            filed_at_epoch: 3,
        })
        .unwrap();
        assert_eq!(reg.events().len(), 3);
        assert!(matches!(reg.events()[0], RegistryEvent::Certified { .. }));
        assert!(matches!(reg.events()[1], RegistryEvent::Certified { .. }));
        assert!(matches!(reg.events()[2], RegistryEvent::Revoked { .. }));
    }
}
