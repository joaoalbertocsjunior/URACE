//! Content-addressed encrypted artifact storage.
//!
//! Replaces Shamir secret sharing as the feature atom protection mechanism.
//! Encryption key held by urace-authority; released only on verified grant.

use chacha20poly1305::{
    aead::{Aead, KeyInit},
    ChaCha20Poly1305, Key, Nonce,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const NONCE_SIZE: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedArtifact {
    /// SHA-256 of plaintext content (content address).
    pub content_digest: String,
    /// ChaCha20Poly1305 ciphertext (includes authentication tag).
    pub ciphertext: Vec<u8>,
    /// Nonce used for encryption.
    pub nonce: [u8; NONCE_SIZE],
    /// Artifact ID.
    pub artifact_id: String,
}

#[derive(Debug)]
pub enum EncryptedStoreError {
    EncryptionFailed,
    DecryptionFailed,
    KeyMissing,
    DigestMismatch,
}

pub struct EncryptedArtifactStore {
    key: [u8; 32],
}

impl EncryptedArtifactStore {
    pub fn new(key: [u8; 32]) -> Self {
        Self { key }
    }

    pub fn encrypt(
        &self,
        artifact_id: &str,
        plaintext: &[u8],
    ) -> Result<EncryptedArtifact, EncryptedStoreError> {
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.key));
        // Deterministic nonce derived from artifact_id SHA-256 (first 12 bytes).
        let digest = Sha256::digest(artifact_id.as_bytes());
        let mut nonce_bytes = [0u8; NONCE_SIZE];
        nonce_bytes.copy_from_slice(&digest[..NONCE_SIZE]);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plaintext)
            .map_err(|_| EncryptedStoreError::EncryptionFailed)?;
        let content_digest = format!("sha256:{}", hex::encode(Sha256::digest(plaintext)));
        Ok(EncryptedArtifact {
            content_digest,
            ciphertext,
            nonce: nonce_bytes,
            artifact_id: artifact_id.to_owned(),
        })
    }

    pub fn decrypt(&self, artifact: &EncryptedArtifact) -> Result<Vec<u8>, EncryptedStoreError> {
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.key));
        let nonce = Nonce::from_slice(&artifact.nonce);
        let plaintext = cipher
            .decrypt(nonce, artifact.ciphertext.as_ref())
            .map_err(|_| EncryptedStoreError::DecryptionFailed)?;
        let computed = format!("sha256:{}", hex::encode(Sha256::digest(&plaintext)));
        if computed != artifact.content_digest {
            return Err(EncryptedStoreError::DigestMismatch);
        }
        Ok(plaintext)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(key: [u8; 32]) -> EncryptedArtifactStore {
        EncryptedArtifactStore::new(key)
    }

    #[test]
    fn test_encrypt_decrypt_roundtrip() {
        let s = store([0x42u8; 32]);
        let artifact = s.encrypt("artifact-1", b"hello world").unwrap();
        let plain = s.decrypt(&artifact).unwrap();
        assert_eq!(plain, b"hello world");
    }

    #[test]
    fn test_wrong_key_decryption_fails() {
        let s1 = store([0x01u8; 32]);
        let s2 = store([0x02u8; 32]);
        let artifact = s1.encrypt("artifact-2", b"secret").unwrap();
        assert!(
            matches!(
                s2.decrypt(&artifact),
                Err(EncryptedStoreError::DecryptionFailed)
            ),
            "wrong key must fail decryption"
        );
    }

    #[test]
    fn test_content_digest_verified_on_decrypt() {
        let s = store([0xAAu8; 32]);
        let mut artifact = s.encrypt("artifact-3", b"original").unwrap();
        // Corrupt the ciphertext so decryption yields wrong or fails.
        // Since AEAD authentication will reject corrupted ciphertext, we instead
        // tamper with the stored digest after a successful decrypt path would
        // return the plaintext — simulate by re-encrypting and then corrupting
        // the content_digest field.
        artifact.content_digest = "sha256:deadbeef".to_owned();
        // The AEAD tag is intact so decryption succeeds, but digest check fails.
        // However, since ciphertext is untouched the plaintext decrypts fine,
        // and the mismatch is caught by the digest check.
        assert!(
            matches!(
                s.decrypt(&artifact),
                Err(EncryptedStoreError::DigestMismatch)
            ),
            "tampered digest must be caught"
        );
    }

    #[test]
    fn test_content_digest_format() {
        let s = store([0x11u8; 32]);
        let artifact = s.encrypt("artifact-4", b"data").unwrap();
        assert!(
            artifact.content_digest.starts_with("sha256:"),
            "content_digest must start with sha256:"
        );
    }
}
