//! Sigstore artifact verification adapter — Tier 2.
//! Feature flag: `sigstore`

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureVerificationResult {
    Valid,
    Invalid { reason: String },
}

#[derive(Debug, Error)]
pub enum ProvenanceAdapterError {
    #[error("provenance adapter not enabled")]
    NotEnabled,
    #[error("verification failed: {0}")]
    VerificationFailed(String),
}

/// Verifies artifact provenance via Sigstore bundle attestations.
pub trait ArtifactSignatureVerifier: Send + Sync {
    /// Verify a Sigstore bundle against an artifact hash.
    fn verify_bundle(
        &self,
        artifact_hash: &str,
        bundle_json: &str,
    ) -> Result<SignatureVerificationResult, ProvenanceAdapterError>;
}

/// No-op implementation — returns `NotEnabled` for all calls.
pub struct NoOpArtifactSignatureVerifier;

impl ArtifactSignatureVerifier for NoOpArtifactSignatureVerifier {
    fn verify_bundle(
        &self,
        _artifact_hash: &str,
        _bundle_json: &str,
    ) -> Result<SignatureVerificationResult, ProvenanceAdapterError> {
        Err(ProvenanceAdapterError::NotEnabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_op_provenance_returns_not_enabled() {
        let verifier = NoOpArtifactSignatureVerifier;
        assert!(matches!(
            verifier.verify_bundle("sha256:abc", "{}"),
            Err(ProvenanceAdapterError::NotEnabled)
        ));
    }
}
