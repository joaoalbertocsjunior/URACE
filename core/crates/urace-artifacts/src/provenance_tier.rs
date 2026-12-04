use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Classifies the provenance level of an artifact entering the acceptance pipeline.
///
/// Tier ordering (weakest → strongest):
///   LocalUnsigned < ExecutorSigned < PeerAttested < CryptographicAttestation
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ProvenanceTier {
    /// Artifact produced and stored locally; no signing, no external attestation.
    LocalUnsigned,
    /// Artifact signed by the executing executor (self-attestation; weakest external tier).
    ExecutorSigned,
    /// Artifact submitted by a peer and attested by that same peer.
    /// Requires a second CryptographicAttestation from a *different* peer before
    /// the artifact is admissible.
    PeerAttested,
    /// Artifact carries a cryptographic attestation (in-toto link, Sigstore bundle, etc.)
    /// from an independent party. Full in-toto verification is Phase 5; this tier
    /// is accepted structurally based on the attestation_ref being present and non-empty.
    CryptographicAttestation,
}

impl ProvenanceTier {
    /// True when the tier alone satisfies the admissibility bar without additional evidence.
    /// PeerAttested does NOT satisfy on its own — it requires a second attestation.
    pub fn self_admissible(&self) -> bool {
        matches!(self, ProvenanceTier::CryptographicAttestation)
    }
}

/// An artifact record with provenance tier classification.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TieredArtifact {
    pub artifact_id: String,
    pub content_hash: String, // SHA-256 hex
    pub tier: ProvenanceTier,
    /// For PeerAttested: the peer_id of the submitting peer.
    pub submitter_peer_id: Option<String>,
    /// For CryptographicAttestation: opaque reference to the attestation bundle.
    /// Phase 5 wires actual in-toto verification against this ref.
    pub attestation_ref: Option<String>,
    pub recorded_at_secs: u64,
}

#[derive(Debug, Error)]
pub enum ArtifactAdmissibilityError {
    #[error("LocalUnsigned artifact is not admissible for external acceptance")]
    LocalUnsigned,
    #[error("PeerAttested artifact requires a second CryptographicAttestation from a different peer; submitter: {submitter_peer_id}")]
    PeerAttestedNeedsSecondAttestation { submitter_peer_id: String },
    #[error("second attestation peer '{attestor_peer_id}' must differ from submitter '{submitter_peer_id}'")]
    SameAttestorAsSubmitter {
        submitter_peer_id: String,
        attestor_peer_id: String,
    },
    #[error("CryptographicAttestation artifact is missing attestation_ref")]
    MissingAttestationRef,
    #[error("artifact {0} not found")]
    NotFound(String),
}

pub struct ArtifactAdmissibilityGate;

impl ArtifactAdmissibilityGate {
    /// Assess whether a tiered artifact is admissible for the acceptance pipeline.
    ///
    /// Rules:
    /// - LocalUnsigned → Err(LocalUnsigned)
    /// - ExecutorSigned → Ok(()) — executor self-attestation is weakly admissible
    /// - PeerAttested → Err(PeerAttestedNeedsSecondAttestation) always (gate forces
    ///   the caller to provide a separate second_attestor_peer_id via assess_peer_attested)
    /// - CryptographicAttestation with empty attestation_ref → Err(MissingAttestationRef)
    /// - CryptographicAttestation with non-empty attestation_ref → Ok(())
    pub fn assess(artifact: &TieredArtifact) -> Result<(), ArtifactAdmissibilityError> {
        match artifact.tier {
            ProvenanceTier::LocalUnsigned => Err(ArtifactAdmissibilityError::LocalUnsigned),
            ProvenanceTier::ExecutorSigned => Ok(()),
            ProvenanceTier::PeerAttested => {
                let submitter_peer_id = artifact
                    .submitter_peer_id
                    .clone()
                    .unwrap_or_else(|| "unknown".to_string());
                Err(ArtifactAdmissibilityError::PeerAttestedNeedsSecondAttestation {
                    submitter_peer_id,
                })
            }
            ProvenanceTier::CryptographicAttestation => {
                match &artifact.attestation_ref {
                    Some(r) if !r.is_empty() => Ok(()),
                    _ => Err(ArtifactAdmissibilityError::MissingAttestationRef),
                }
            }
        }
    }

    /// Assess a PeerAttested artifact given an independent attestation from a second peer.
    ///
    /// The second attestor must be different from the submitter.
    /// Returns Ok(()) when the attestor != submitter and the second attestation is present.
    pub fn assess_peer_attested(
        artifact: &TieredArtifact,
        second_attestor_peer_id: &str,
    ) -> Result<(), ArtifactAdmissibilityError> {
        if artifact.tier != ProvenanceTier::PeerAttested {
            // Caller may pass any tier; fall back to standard assess logic.
            return Self::assess(artifact);
        }

        let submitter_peer_id = artifact
            .submitter_peer_id
            .clone()
            .unwrap_or_else(|| "unknown".to_string());

        if second_attestor_peer_id == submitter_peer_id {
            return Err(ArtifactAdmissibilityError::SameAttestorAsSubmitter {
                submitter_peer_id,
                attestor_peer_id: second_attestor_peer_id.to_string(),
            });
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_artifact(
        tier: ProvenanceTier,
        submitter_peer_id: Option<&str>,
        attestation_ref: Option<&str>,
    ) -> TieredArtifact {
        TieredArtifact {
            artifact_id: "test-artifact-1".to_string(),
            content_hash: "abc123".to_string(),
            tier,
            submitter_peer_id: submitter_peer_id.map(|s| s.to_string()),
            attestation_ref: attestation_ref.map(|s| s.to_string()),
            recorded_at_secs: 0,
        }
    }

    #[test]
    fn local_unsigned_inadmissible() {
        let artifact = make_artifact(ProvenanceTier::LocalUnsigned, None, None);
        let result = ArtifactAdmissibilityGate::assess(&artifact);
        assert!(matches!(result, Err(ArtifactAdmissibilityError::LocalUnsigned)));
    }

    #[test]
    fn executor_signed_admissible() {
        let artifact = make_artifact(ProvenanceTier::ExecutorSigned, None, None);
        assert!(ArtifactAdmissibilityGate::assess(&artifact).is_ok());
    }

    #[test]
    fn peer_attested_requires_second_attestation() {
        let artifact = make_artifact(ProvenanceTier::PeerAttested, Some("peer-a"), None);
        let result = ArtifactAdmissibilityGate::assess(&artifact);
        assert!(matches!(
            result,
            Err(ArtifactAdmissibilityError::PeerAttestedNeedsSecondAttestation {
                submitter_peer_id,
            }) if submitter_peer_id == "peer-a"
        ));
    }

    #[test]
    fn peer_attested_with_same_attestor_rejected() {
        let artifact = make_artifact(ProvenanceTier::PeerAttested, Some("peer-a"), None);
        let result = ArtifactAdmissibilityGate::assess_peer_attested(&artifact, "peer-a");
        assert!(matches!(
            result,
            Err(ArtifactAdmissibilityError::SameAttestorAsSubmitter {
                submitter_peer_id,
                attestor_peer_id,
            }) if submitter_peer_id == "peer-a" && attestor_peer_id == "peer-a"
        ));
    }

    #[test]
    fn peer_attested_with_different_attestor_admitted() {
        let artifact = make_artifact(ProvenanceTier::PeerAttested, Some("peer-a"), None);
        let result = ArtifactAdmissibilityGate::assess_peer_attested(&artifact, "peer-b");
        assert!(result.is_ok());
    }

    #[test]
    fn cryptographic_attestation_without_ref_rejected() {
        let artifact = make_artifact(ProvenanceTier::CryptographicAttestation, None, None);
        let result = ArtifactAdmissibilityGate::assess(&artifact);
        assert!(matches!(
            result,
            Err(ArtifactAdmissibilityError::MissingAttestationRef)
        ));
    }

    #[test]
    fn cryptographic_attestation_with_empty_ref_rejected() {
        let artifact = make_artifact(ProvenanceTier::CryptographicAttestation, None, Some(""));
        let result = ArtifactAdmissibilityGate::assess(&artifact);
        assert!(matches!(
            result,
            Err(ArtifactAdmissibilityError::MissingAttestationRef)
        ));
    }

    #[test]
    fn cryptographic_attestation_with_ref_admitted() {
        let artifact = make_artifact(
            ProvenanceTier::CryptographicAttestation,
            None,
            Some("sha256:deadbeef"),
        );
        assert!(ArtifactAdmissibilityGate::assess(&artifact).is_ok());
    }

    #[test]
    fn provenance_tier_ordering() {
        assert!(ProvenanceTier::LocalUnsigned < ProvenanceTier::ExecutorSigned);
        assert!(ProvenanceTier::ExecutorSigned < ProvenanceTier::PeerAttested);
        assert!(ProvenanceTier::PeerAttested < ProvenanceTier::CryptographicAttestation);
    }
}
