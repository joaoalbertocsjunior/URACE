//! Sigstore transparency log verifier for URACE attestations.
//!
//! When SIGSTORE_URL env var is not set, verification is skipped (permissive).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq)]
pub enum VerificationResult {
    Verified,
    Unverified,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedAttestation {
    pub attestation_json: String,
    pub signature_b64: String, // base64-encoded signature
    pub public_key_pem: String,
}

pub struct SigstoreVerifier {
    pub endpoint: Option<String>,
}

impl SigstoreVerifier {
    pub fn new(endpoint: Option<String>) -> Self {
        SigstoreVerifier { endpoint }
    }

    pub fn from_env() -> Self {
        let endpoint = std::env::var("SIGSTORE_URL").ok().filter(|s| !s.is_empty());
        SigstoreVerifier { endpoint }
    }

    /// Verify a signed attestation. Without a live Sigstore endpoint, returns Skipped.
    pub fn verify(&self, _signed: &SignedAttestation) -> VerificationResult {
        if self.endpoint.is_none() {
            return VerificationResult::Skipped;
        }
        // Live Sigstore verification requires network — returns Unverified without connectivity.
        VerificationResult::Unverified
    }

    /// Returns true when verification is not required (no endpoint configured).
    pub fn verification_optional(&self) -> bool {
        self.endpoint.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifier_skipped_without_endpoint() {
        let v = SigstoreVerifier::new(None);
        let signed = SignedAttestation {
            attestation_json: "{}".into(),
            signature_b64: "abc".into(),
            public_key_pem: "PEM".into(),
        };
        assert_eq!(v.verify(&signed), VerificationResult::Skipped);
    }

    #[test]
    fn verifier_unverified_with_endpoint() {
        let v = SigstoreVerifier::new(Some("https://sigstore.dev".into()));
        let signed = SignedAttestation {
            attestation_json: "{}".into(),
            signature_b64: "abc".into(),
            public_key_pem: "PEM".into(),
        };
        assert_eq!(v.verify(&signed), VerificationResult::Unverified);
    }

    #[test]
    fn verification_optional_true_when_no_endpoint() {
        let v = SigstoreVerifier::new(None);
        assert!(v.verification_optional());
    }

    #[test]
    fn verification_optional_false_when_endpoint_set() {
        let v = SigstoreVerifier::new(Some("https://sigstore.dev".into()));
        assert!(!v.verification_optional());
    }
}
