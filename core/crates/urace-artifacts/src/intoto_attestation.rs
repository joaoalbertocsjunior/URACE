//! DSSE/in-toto provenance attestations on accepted URACE artifacts.
//!
//! Wraps in-toto statements in a DSSE-style Ed25519 envelope. Avoids a circular
//! dependency on urace-authority by keeping a minimal local signing implementation.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const PREDICATE_TYPE_SLSA_PROVENANCE: &str = "https://slsa.dev/provenance/v1";
pub const PREDICATE_TYPE_URACE_ACCEPTANCE: &str = "https://urace.dev/acceptance/v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InTotoSubject {
    pub name: String,
    /// Digest map — e.g. `{"sha256": "<hex>"}`.
    pub digest: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InTotoStatement {
    #[serde(rename = "_type")]
    pub statement_type: String,
    pub subject: Vec<InTotoSubject>,
    pub predicate_type: String,
    pub predicate: serde_json::Value,
}

impl InTotoStatement {
    /// Build an acceptance attestation for `artifact_name` at the given epoch.
    pub fn acceptance(
        artifact_name: &str,
        digest_sha256: &str,
        accepted_by: &str,
        epoch: u64,
    ) -> Self {
        Self {
            statement_type: "https://in-toto.io/Statement/v0.1".to_owned(),
            subject: vec![InTotoSubject {
                name: artifact_name.to_owned(),
                digest: [("sha256".to_owned(), digest_sha256.to_owned())].into(),
            }],
            predicate_type: PREDICATE_TYPE_URACE_ACCEPTANCE.to_owned(),
            predicate: serde_json::json!({
                "accepted_by": accepted_by,
                "acceptance_epoch": epoch,
            }),
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
}

/// An in-toto statement signed with Ed25519 and wrapped in a DSSE-style envelope.
///
/// To avoid circular dependencies with urace-authority, signing is performed locally.
/// Verification is self-contained: the signer's public key and signature are stored
/// alongside the statement, allowing any verifier to check without authority contact.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProvenanceAttestation {
    pub statement: InTotoStatement,
    /// SHA-256 of the serialized statement bytes as "sha256:<hex>".
    pub envelope_digest: String,
    /// Hex-encoded Ed25519 public key (32 bytes).
    pub signer_pubkey: String,
    /// Hex-encoded Ed25519 signature (64 bytes) over statement bytes.
    pub signature: String,
}

impl ProvenanceAttestation {
    pub fn sign(statement: InTotoStatement, key: &ed25519_dalek::SigningKey) -> Self {
        use ed25519_dalek::Signer;
        use sha2::Digest;
        let bytes = statement.to_bytes();
        let digest =
            format!("sha256:{}", hex::encode(sha2::Sha256::digest(&bytes)));
        let sig = key.sign(&bytes);
        Self {
            statement,
            envelope_digest: digest,
            signer_pubkey: hex::encode(key.verifying_key().as_bytes()),
            signature: hex::encode(sig.to_bytes()),
        }
    }

    pub fn verify(&self) -> bool {
        let pubkey_bytes = match hex::decode(&self.signer_pubkey) {
            Ok(b) => b,
            Err(_) => return false,
        };
        let arr: [u8; 32] = match pubkey_bytes.try_into() {
            Ok(a) => a,
            Err(_) => return false,
        };
        let vk = match ed25519_dalek::VerifyingKey::from_bytes(&arr) {
            Ok(k) => k,
            Err(_) => return false,
        };
        let sig_bytes = match hex::decode(&self.signature) {
            Ok(b) => b,
            Err(_) => return false,
        };
        let sig_arr: [u8; 64] = match sig_bytes.try_into() {
            Ok(a) => a,
            Err(_) => return false,
        };
        let sig = ed25519_dalek::Signature::from_bytes(&sig_arr);
        let bytes = self.statement.to_bytes();
        vk.verify_strict(&bytes, &sig).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use rand::rngs::OsRng;

    #[test]
    fn test_in_toto_statement_acceptance() {
        let stmt = InTotoStatement::acceptance(
            "artifact.wasm",
            "abcdef01",
            "peer-node-1",
            42,
        );
        assert_eq!(stmt.subject.len(), 1);
        assert_eq!(stmt.subject[0].name, "artifact.wasm");
        assert!(
            stmt.subject[0].digest.contains_key("sha256"),
            "subject digest must contain sha256 key"
        );
        assert_eq!(stmt.subject[0].digest["sha256"], "abcdef01");
        assert_eq!(stmt.predicate_type, PREDICATE_TYPE_URACE_ACCEPTANCE);
    }

    #[test]
    fn test_provenance_attestation_sign_verify() {
        let key = SigningKey::generate(&mut OsRng);
        let stmt = InTotoStatement::acceptance("cap.wasm", "deadbeef", "verifier-1", 100);
        let attestation = ProvenanceAttestation::sign(stmt, &key);
        assert!(attestation.verify(), "freshly signed attestation must verify");
    }

    #[test]
    fn test_provenance_attestation_tampered_rejected() {
        let key = SigningKey::generate(&mut OsRng);
        let stmt = InTotoStatement::acceptance("cap.wasm", "cafebabe", "verifier-2", 200);
        let mut attestation = ProvenanceAttestation::sign(stmt, &key);
        // Mutate the statement after signing — the signature no longer covers the new bytes.
        attestation.statement.subject[0].name = "evil.wasm".to_owned();
        assert!(
            !attestation.verify(),
            "tampered statement must fail verification"
        );
    }
}
