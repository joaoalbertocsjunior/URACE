//! Content-addressed encrypted artifact storage with an AuthorizedKeyBroker.
//!
//! Replaces Shamir secret sharing as the feature atom protection mechanism.
//! Each artifact is encrypted with ChaCha20Poly1305; the encryption key is held by an
//! `AuthorizedKeyBroker` and released only on verified grant.

use chacha20poly1305::{
    aead::{Aead, KeyInit},
    ChaCha20Poly1305, Key, Nonce,
};
use sha2::Digest;

pub const KEY_SIZE: usize = 32;
pub const NONCE_SIZE: usize = 12;

pub struct EncryptedArtifact {
    /// SHA-256 of plaintext as "sha256:<hex>" (content address).
    pub content_digest: String,
    /// ChaCha20Poly1305 ciphertext (includes authentication tag).
    pub ciphertext: Vec<u8>,
    /// Nonce used for encryption.
    pub nonce: [u8; NONCE_SIZE],
    /// ID of the key registered in the `AuthorizedKeyBroker`.
    pub key_id: String,
}

#[derive(Debug)]
pub enum EncryptionError {
    EncryptFailed,
    DecryptFailed,
}

impl EncryptedArtifact {
    /// Encrypt `plaintext` using `key`, recording the `key_id` for later broker lookup.
    ///
    /// Uses a deterministic nonce derived from SHA-256(key || content_digest) so that
    /// identical (key, plaintext) pairs always produce the same ciphertext — determinism
    /// is intentional here because the content digest is part of the nonce input.
    pub fn encrypt(
        plaintext: &[u8],
        key: &[u8; KEY_SIZE],
        key_id: &str,
    ) -> Result<Self, EncryptionError> {
        let content_digest = format!("sha256:{}", hex::encode(sha2::Sha256::digest(plaintext)));
        let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
        let nonce_bytes: [u8; NONCE_SIZE] = {
            let mut n = [0u8; NONCE_SIZE];
            let hash = sha2::Sha256::digest([key.as_slice(), content_digest.as_bytes()].concat());
            n.copy_from_slice(&hash[..NONCE_SIZE]);
            n
        };
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plaintext)
            .map_err(|_| EncryptionError::EncryptFailed)?;
        Ok(Self {
            content_digest,
            ciphertext,
            nonce: nonce_bytes,
            key_id: key_id.to_owned(),
        })
    }

    pub fn decrypt(&self, key: &[u8; KEY_SIZE]) -> Result<Vec<u8>, EncryptionError> {
        let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
        let nonce = Nonce::from_slice(&self.nonce);
        cipher
            .decrypt(nonce, self.ciphertext.as_ref())
            .map_err(|_| EncryptionError::DecryptFailed)
    }

    pub fn verify_plaintext(&self, plaintext: &[u8]) -> bool {
        let expected = format!("sha256:{}", hex::encode(sha2::Sha256::digest(plaintext)));
        self.content_digest == expected
    }
}

/// Authority-controlled key broker interface.
///
/// Callers present an `artifact_id` and a `grant_ref` (opaque string referencing a verified
/// authority grant) to obtain the decryption key for the named artifact.
/// The in-memory implementation (`AuthorizedKeyBroker`) skips grant verification — production
/// deployments implement this trait with an authority round-trip.
pub trait KeyBroker {
    type Error: std::fmt::Debug;
    fn release_key(
        &self,
        artifact_id: &str,
        grant_ref: &str,
    ) -> Result<[u8; KEY_SIZE], Self::Error>;
}

/// Holds encryption keys indexed by ID; releases them only via an authority-verified path.
///
/// In production, callers must present a verified `AuthorityGrant` before invoking
/// `release_key`. The grant verification is the caller's responsibility — this broker
/// models the key-custody interface.
pub struct AuthorizedKeyBroker {
    keys: std::collections::HashMap<String, [u8; KEY_SIZE]>,
}

impl AuthorizedKeyBroker {
    pub fn new() -> Self {
        Self {
            keys: Default::default(),
        }
    }

    /// Register a key under `key_id`. Must only be called from an authority-authorized path.
    pub fn register_key(&mut self, key_id: &str, key: [u8; KEY_SIZE]) {
        self.keys.insert(key_id.to_owned(), key);
    }

    /// Look up the key for `key_id` without authority verification; for internal use.
    pub fn get_key_direct(&self, key_id: &str) -> Option<[u8; KEY_SIZE]> {
        self.keys.get(key_id).copied()
    }

    pub fn has_key(&self, key_id: &str) -> bool {
        self.keys.contains_key(key_id)
    }
}

impl Default for AuthorizedKeyBroker {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug)]
pub struct KeyNotFound(pub String);

impl KeyBroker for AuthorizedKeyBroker {
    type Error = KeyNotFound;
    /// Release key for `artifact_id`; `grant_ref` is accepted as-is in this stub.
    fn release_key(
        &self,
        artifact_id: &str,
        _grant_ref: &str,
    ) -> Result<[u8; KEY_SIZE], Self::Error> {
        self.keys
            .get(artifact_id)
            .copied()
            .ok_or_else(|| KeyNotFound(artifact_id.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_KEY: [u8; KEY_SIZE] = [0x42u8; KEY_SIZE];
    const TEST_KEY2: [u8; KEY_SIZE] = [0xABu8; KEY_SIZE];

    #[test]
    fn test_encrypt_decrypt_roundtrip() {
        let plaintext = b"urace feature atom payload";
        let artifact = EncryptedArtifact::encrypt(plaintext, &TEST_KEY, "key-1").unwrap();
        let decrypted = artifact.decrypt(&TEST_KEY).unwrap();
        assert_eq!(decrypted, plaintext);
    }

    #[test]
    fn test_encrypted_digest_matches() {
        let plaintext = b"content digest test";
        let artifact = EncryptedArtifact::encrypt(plaintext, &TEST_KEY, "key-2").unwrap();
        let decrypted = artifact.decrypt(&TEST_KEY).unwrap();
        assert!(
            artifact.verify_plaintext(&decrypted),
            "content digest must match decrypted plaintext"
        );
    }

    #[test]
    fn test_decrypt_wrong_key_fails() {
        let plaintext = b"secret payload";
        let artifact = EncryptedArtifact::encrypt(plaintext, &TEST_KEY, "key-3").unwrap();
        let result = artifact.decrypt(&TEST_KEY2);
        assert!(
            matches!(result, Err(EncryptionError::DecryptFailed)),
            "wrong key must yield DecryptFailed"
        );
    }

    #[test]
    fn test_key_broker_register_release() {
        let mut broker = AuthorizedKeyBroker::new();
        broker.register_key("broker-key-1", TEST_KEY);
        let released = broker.get_key_direct("broker-key-1");
        assert_eq!(
            released,
            Some(TEST_KEY),
            "released key must match registered key"
        );
    }

    #[test]
    fn test_key_broker_missing_key() {
        let broker = AuthorizedKeyBroker::new();
        assert_eq!(
            broker.get_key_direct("nonexistent"),
            None,
            "unknown key must return None"
        );
    }

    #[test]
    fn test_key_broker_trait_release_key_ok() {
        use super::KeyBroker;
        let mut broker = AuthorizedKeyBroker::new();
        broker.register_key("artifact-abc", TEST_KEY);
        let key = broker
            .release_key("artifact-abc", "grant-ref-1")
            .expect("key must be released");
        assert_eq!(key, TEST_KEY);
    }

    #[test]
    fn test_key_broker_trait_release_key_missing() {
        use super::KeyBroker;
        let broker = AuthorizedKeyBroker::new();
        assert!(broker.release_key("not-registered", "grant-1").is_err());
    }
}
