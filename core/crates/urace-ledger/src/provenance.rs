//! L5 — Signed in-toto SLSA-3 claim provenance.
//! Each accepted claim gets a ClaimProvenance signed by the node's Ed25519 key.

use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Input artifact (source file + content digest).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Material {
    pub uri: String,
    pub digest: BTreeMap<String, String>,
}

/// Output artifact (produced file + content digest).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Product {
    pub uri: String,
    pub digest: BTreeMap<String, String>,
}

/// Full provenance record for one accepted claim.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimProvenance {
    pub claim_id: String,
    pub spec_hash: String,
    pub diff_hash: String,
    pub executor_class: String,
    pub executor_commit_hash: Option<String>,
    pub gate_decisions: BTreeMap<String, String>,
    pub rng_seed: u64,
    pub replay_tape_hash: String,
    /// Unix epoch seconds.
    pub ts: u64,
    pub builder_id: String,
    pub materials: Vec<Material>,
    pub products: Vec<Product>,
}

impl ClaimProvenance {
    pub fn new(claim_id: impl Into<String>, builder_id: impl Into<String>) -> Self {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self {
            claim_id: claim_id.into(),
            spec_hash: String::new(),
            diff_hash: String::new(),
            executor_class: String::new(),
            executor_commit_hash: None,
            gate_decisions: BTreeMap::new(),
            rng_seed: 0,
            replay_tape_hash: String::new(),
            ts,
            builder_id: builder_id.into(),
            materials: vec![],
            products: vec![],
        }
    }
}

/// Signed wrapper around `ClaimProvenance`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedProvenance {
    /// JSON-serialized `ClaimProvenance`.
    pub payload: Vec<u8>,
    /// Ed25519 signature over `payload`.
    pub signature: Vec<u8>,
    /// Hex-encoded public key fingerprint.
    pub key_id: String,
}

/// Manages the node's Ed25519 signing key and signs/verifies provenance records.
pub struct ProvenanceSigner {
    pub(crate) key: SigningKey,
}

impl ProvenanceSigner {
    /// Load from raw 32-byte key file or generate a new key and persist it.
    pub fn load_or_create(path: &Path) -> anyhow::Result<Self> {
        if path.exists() {
            let bytes = std::fs::read(path)?;
            if bytes.len() < 32 {
                anyhow::bail!("key file too short at {}", path.display());
            }
            let arr: [u8; 32] = bytes[..32]
                .try_into()
                .map_err(|_| anyhow::anyhow!("bad key length"))?;
            Ok(Self {
                key: SigningKey::from_bytes(&arr),
            })
        } else {
            let key = SigningKey::generate(&mut OsRng);
            if let Some(p) = path.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::write(path, key.to_bytes())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            }
            Ok(Self { key })
        }
    }

    /// Sign a `ClaimProvenance` record.
    pub fn sign(&self, p: &ClaimProvenance) -> anyhow::Result<SignedProvenance> {
        let payload = serde_json::to_vec(p)?;
        let sig = self.key.sign(&payload);
        let key_id = hex::encode(self.key.verifying_key().to_bytes());
        Ok(SignedProvenance {
            payload,
            signature: sig.to_bytes().to_vec(),
            key_id,
        })
    }

    /// Verify a `SignedProvenance` against a list of trusted public keys.
    pub fn verify(sp: &SignedProvenance, pub_keys: &[VerifyingKey]) -> anyhow::Result<bool> {
        let sig_arr: [u8; 64] = sp
            .signature
            .as_slice()
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid signature length"))?;
        let sig = ed25519_dalek::Signature::from_bytes(&sig_arr);
        for key in pub_keys {
            if key.verify(&sp.payload, &sig).is_ok() {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn make_signer() -> (ProvenanceSigner, TempDir) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("signing.key");
        let signer = ProvenanceSigner::load_or_create(&path).unwrap();
        (signer, dir)
    }

    #[test]
    fn round_trip_sign_verify() {
        let (signer, _dir) = make_signer();
        let p = ClaimProvenance::new("claim-123", "node-1");
        let sp = signer.sign(&p).unwrap();
        let pub_key = signer.key.verifying_key();
        let ok = ProvenanceSigner::verify(&sp, &[pub_key]).unwrap();
        assert!(ok);
    }

    #[test]
    fn tampered_payload_fails_verify() {
        let (signer, _dir) = make_signer();
        let p = ClaimProvenance::new("claim-456", "node-1");
        let mut sp = signer.sign(&p).unwrap();
        sp.payload[0] ^= 0xff;
        let pub_key = signer.key.verifying_key();
        let ok = ProvenanceSigner::verify(&sp, &[pub_key]).unwrap();
        assert!(!ok);
    }

    #[test]
    fn verify_fails_without_authorized_key() {
        let (signer1, _dir1) = make_signer();
        let (signer2, _dir2) = make_signer();
        let p = ClaimProvenance::new("claim-789", "node-1");
        let sp = signer1.sign(&p).unwrap();
        let wrong_key = signer2.key.verifying_key();
        let ok = ProvenanceSigner::verify(&sp, &[wrong_key]).unwrap();
        assert!(!ok);
    }

    #[test]
    fn load_or_create_is_idempotent() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("key.bin");
        let s1 = ProvenanceSigner::load_or_create(&path).unwrap();
        let s2 = ProvenanceSigner::load_or_create(&path).unwrap();
        assert_eq!(s1.key.to_bytes(), s2.key.to_bytes());
    }
}
