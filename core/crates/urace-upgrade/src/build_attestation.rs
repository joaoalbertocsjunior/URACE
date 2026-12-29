//! G3 — Build attestation: N-of-M Ed25519 multi-signature binding of a deployable binary
//! to its source commit, verified against an on-disk BuilderTrustRoot.

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuilderSignature {
    pub builder_id: String,
    pub signature_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildAttestation {
    pub binary_hash: String,
    pub source_commit: String,
    pub built_at_unix: u64,
    pub signatures: Vec<BuilderSignature>,
}

#[derive(Debug, thiserror::Error)]
pub enum BuildAttestationError {
    #[error("binary hash mismatch")]
    BinaryHashMismatch,
    #[error("attestation expired")]
    Expired,
    #[error("quorum not met: {got}/{need}")]
    QuorumNotMet { got: usize, need: usize },
    #[error("untrusted builder: {0}")]
    UntrustedBuilder(String),
    #[error("bad signature from builder: {0}")]
    BadSignature(String),
}

impl BuildAttestation {
    fn payload_bytes(&self) -> Vec<u8> {
        let canonical = serde_json::json!({
            "binary_hash": self.binary_hash,
            "source_commit": self.source_commit,
            "built_at_unix": self.built_at_unix,
        });
        serde_json::to_vec(&canonical).unwrap_or_default()
    }

    pub fn verify(
        &self,
        expected_binary_hash: &str,
        trust_root: &crate::trust_root::BuilderTrustRoot,
    ) -> Result<(), BuildAttestationError> {
        if self.binary_hash != expected_binary_hash {
            return Err(BuildAttestationError::BinaryHashMismatch);
        }
        let payload = self.payload_bytes();
        let mut valid = 0usize;
        for s in &self.signatures {
            let Some(pk_hex) = trust_root.is_trusted(&s.builder_id) else {
                return Err(BuildAttestationError::UntrustedBuilder(
                    s.builder_id.clone(),
                ));
            };
            let pk_bytes = hex::decode(pk_hex)
                .map_err(|_| BuildAttestationError::BadSignature(s.builder_id.clone()))?;
            let pk_arr: [u8; 32] = pk_bytes
                .try_into()
                .map_err(|_| BuildAttestationError::BadSignature(s.builder_id.clone()))?;
            let vk = VerifyingKey::from_bytes(&pk_arr)
                .map_err(|_| BuildAttestationError::BadSignature(s.builder_id.clone()))?;
            let sig_bytes = hex::decode(&s.signature_hex)
                .map_err(|_| BuildAttestationError::BadSignature(s.builder_id.clone()))?;
            let sig_arr: [u8; 64] = sig_bytes
                .try_into()
                .map_err(|_| BuildAttestationError::BadSignature(s.builder_id.clone()))?;
            let sig = Signature::from_bytes(&sig_arr);
            if vk.verify(&payload, &sig).is_ok() {
                valid += 1;
            }
        }
        if valid < trust_root.quorum {
            return Err(BuildAttestationError::QuorumNotMet {
                got: valid,
                need: trust_root.quorum,
            });
        }
        Ok(())
    }

    pub fn is_expired(&self, now_unix: u64, max_age_secs: u64) -> bool {
        self.built_at_unix + max_age_secs < now_unix
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trust_root::BuilderTrustRoot;
    use ed25519_dalek::{Signer, SigningKey};
    use std::collections::HashMap;

    fn make_trust_root(builders: HashMap<String, String>, quorum: usize) -> BuilderTrustRoot {
        BuilderTrustRoot { builders, quorum }
    }

    fn sign_attestation(attest: &BuildAttestation, signing_key: &SigningKey) -> String {
        let payload = attest.payload_bytes();
        let sig = signing_key.sign(&payload);
        hex::encode(sig.to_bytes())
    }

    #[test]
    fn verify_fails_when_quorum_not_met() {
        let sk = SigningKey::from_bytes(&[1u8; 32]);
        let vk = sk.verifying_key();
        let pk_hex = hex::encode(vk.to_bytes());

        let mut builders = HashMap::new();
        builders.insert("builder-a".to_string(), pk_hex);
        // quorum=2 but only one trusted builder and one signature
        let trust_root = make_trust_root(builders, 2);

        let mut attest = BuildAttestation {
            binary_hash: "hash-abc".to_string(),
            source_commit: "commit-123".to_string(),
            built_at_unix: 1_000_000,
            signatures: vec![],
        };
        let sig_hex = sign_attestation(&attest, &sk);
        attest.signatures.push(BuilderSignature {
            builder_id: "builder-a".to_string(),
            signature_hex: sig_hex,
        });

        let result = attest.verify("hash-abc", &trust_root);
        assert!(matches!(
            result,
            Err(BuildAttestationError::QuorumNotMet { got: 1, need: 2 })
        ));
    }

    #[test]
    fn verify_passes_with_exact_quorum() {
        let sk_a = SigningKey::from_bytes(&[1u8; 32]);
        let sk_b = SigningKey::from_bytes(&[2u8; 32]);
        let pk_hex_a = hex::encode(sk_a.verifying_key().to_bytes());
        let pk_hex_b = hex::encode(sk_b.verifying_key().to_bytes());

        let mut builders = HashMap::new();
        builders.insert("builder-a".to_string(), pk_hex_a);
        builders.insert("builder-b".to_string(), pk_hex_b);
        let trust_root = make_trust_root(builders, 2);

        let mut attest = BuildAttestation {
            binary_hash: "hash-abc".to_string(),
            source_commit: "commit-123".to_string(),
            built_at_unix: 1_000_000,
            signatures: vec![],
        };
        let sig_a = sign_attestation(&attest, &sk_a);
        let sig_b = sign_attestation(&attest, &sk_b);
        attest.signatures.push(BuilderSignature {
            builder_id: "builder-a".to_string(),
            signature_hex: sig_a,
        });
        attest.signatures.push(BuilderSignature {
            builder_id: "builder-b".to_string(),
            signature_hex: sig_b,
        });

        let result = attest.verify("hash-abc", &trust_root);
        assert!(result.is_ok());
    }

    #[test]
    fn wrong_binary_hash_fails() {
        let sk = SigningKey::from_bytes(&[1u8; 32]);
        let pk_hex = hex::encode(sk.verifying_key().to_bytes());
        let mut builders = HashMap::new();
        builders.insert("builder-a".to_string(), pk_hex);
        let trust_root = make_trust_root(builders, 1);

        let mut attest = BuildAttestation {
            binary_hash: "hash-abc".to_string(),
            source_commit: "commit-123".to_string(),
            built_at_unix: 1_000_000,
            signatures: vec![],
        };
        let sig_hex = sign_attestation(&attest, &sk);
        attest.signatures.push(BuilderSignature {
            builder_id: "builder-a".to_string(),
            signature_hex: sig_hex,
        });

        let result = attest.verify("wrong-hash", &trust_root);
        assert!(matches!(
            result,
            Err(BuildAttestationError::BinaryHashMismatch)
        ));
    }

    #[test]
    fn untrusted_builder_rejected() {
        let trust_root = make_trust_root(HashMap::new(), 1);

        let attest = BuildAttestation {
            binary_hash: "hash-abc".to_string(),
            source_commit: "commit-123".to_string(),
            built_at_unix: 1_000_000,
            signatures: vec![BuilderSignature {
                builder_id: "unknown-builder".to_string(),
                signature_hex: "00".repeat(64),
            }],
        };

        let result = attest.verify("hash-abc", &trust_root);
        assert!(matches!(
            result,
            Err(BuildAttestationError::UntrustedBuilder(_))
        ));
    }

    #[test]
    fn expired_attestation_detected() {
        let attest = BuildAttestation {
            binary_hash: "hash-abc".to_string(),
            source_commit: "commit-123".to_string(),
            built_at_unix: 1_000_000,
            signatures: vec![],
        };
        let max_age_secs = 86_400;
        assert!(attest.is_expired(1_000_000 + 86_400 + 1, max_age_secs));
        assert!(!attest.is_expired(1_000_000 + 86_400, max_age_secs));
    }
}
