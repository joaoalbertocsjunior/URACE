//! Asymmetric Ed25519 signatures over ledger entries for independent third-party verifiability.

use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
use sha2::Digest;
use uuid::Uuid;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SignedLedgerEntry {
    pub entry_id: String,
    pub prev_entry_hash: String,
    pub timestamp_ms: u64,
    pub payload_digest: String,
    pub author_pubkey: String,
    pub sequence: u64,
    pub signature: String,
}

impl SignedLedgerEntry {
    pub fn new(prev_hash: &str, payload: &[u8], sequence: u64, key: &SigningKey) -> Self {
        let payload_digest = hex::encode(sha2::Sha256::digest(payload));
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let author_pubkey = hex::encode(key.verifying_key().to_bytes());
        let mut entry = Self {
            entry_id: Uuid::now_v7().to_string(),
            prev_entry_hash: prev_hash.to_owned(),
            timestamp_ms: now_ms,
            payload_digest,
            author_pubkey,
            sequence,
            signature: String::new(),
        };
        let canonical = entry.canonical_bytes();
        let sig: ed25519_dalek::Signature = key.sign(&canonical);
        entry.signature = hex::encode(sig.to_bytes());
        entry
    }

    pub fn verify(&self, author_key: &VerifyingKey) -> Result<(), SignatureError> {
        let expected_pubkey = hex::encode(author_key.to_bytes());
        if self.author_pubkey != expected_pubkey {
            return Err(SignatureError::InvalidPublicKey);
        }
        let sig_bytes = hex::decode(&self.signature).map_err(|_| SignatureError::SignatureInvalid)?;
        let sig_arr: [u8; 64] = sig_bytes.try_into().map_err(|_| SignatureError::SignatureInvalid)?;
        let sig = ed25519_dalek::Signature::from_bytes(&sig_arr);
        let canonical = self.canonical_bytes();
        author_key.verify(&canonical, &sig).map_err(|_| SignatureError::SignatureInvalid)
    }

    fn canonical_bytes(&self) -> Vec<u8> {
        let mut c = self.clone();
        c.signature = String::new();
        serde_json::to_vec(&c).unwrap_or_default()
    }
}

/// Verify a chain of signed entries: each entry's prev_entry_hash must match SHA-256 of previous.
pub fn verify_chain(entries: &[SignedLedgerEntry], author_key: &VerifyingKey) -> Result<(), ChainError> {
    for (i, entry) in entries.iter().enumerate() {
        entry.verify(author_key).map_err(|_| ChainError::InvalidSignature(i))?;
        if i > 0 {
            let prev_bytes = serde_json::to_vec(&entries[i - 1]).unwrap_or_default();
            let expected_prev_hash = hex::encode(sha2::Sha256::digest(&prev_bytes));
            if entry.prev_entry_hash != expected_prev_hash {
                return Err(ChainError::BrokenChain(i));
            }
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
pub enum SignatureError {
    InvalidPublicKey,
    SignatureInvalid,
}

#[derive(Debug, PartialEq)]
pub enum ChainError {
    InvalidSignature(usize),
    BrokenChain(usize),
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use rand::rngs::OsRng;

    fn gen_key() -> SigningKey {
        SigningKey::generate(&mut OsRng)
    }

    fn build_chain(n: usize, key: &SigningKey) -> Vec<SignedLedgerEntry> {
        let mut entries = Vec::with_capacity(n);
        let mut prev_hash = "0".repeat(64);
        for i in 0..n {
            let payload = format!("payload-{}", i);
            let entry = SignedLedgerEntry::new(&prev_hash, payload.as_bytes(), i as u64, key);
            prev_hash = hex::encode(sha2::Sha256::digest(&serde_json::to_vec(&entry).unwrap()));
            entries.push(entry);
        }
        entries
    }

    #[test]
    fn test_signed_entry_roundtrip() {
        let key = gen_key();
        let entry = SignedLedgerEntry::new(&"0".repeat(64), b"hello", 0, &key);
        assert!(entry.verify(&key.verifying_key()).is_ok());
    }

    #[test]
    fn test_tampered_entry_rejected() {
        let key = gen_key();
        let mut entry = SignedLedgerEntry::new(&"0".repeat(64), b"hello", 0, &key);
        // flip a byte in payload_digest
        let mut digest = entry.payload_digest.clone().into_bytes();
        digest[0] ^= 0x01;
        entry.payload_digest = String::from_utf8(digest).unwrap();
        assert!(entry.verify(&key.verifying_key()).is_err());
    }

    #[test]
    fn test_chain_verify_ok() {
        let key = gen_key();
        let chain = build_chain(3, &key);
        assert!(verify_chain(&chain, &key.verifying_key()).is_ok());
    }

    #[test]
    fn test_chain_broken_link_detected() {
        let key = gen_key();
        let mut chain = build_chain(3, &key);
        // corrupt prev_entry_hash of entry[2]
        chain[2].prev_entry_hash = "deadbeef".repeat(8);
        // re-sign entry[2] so signature is valid but chain is broken
        let payload = b"payload-2";
        let fixed = SignedLedgerEntry::new(&chain[2].prev_entry_hash, payload, 2, &key);
        chain[2].payload_digest = fixed.payload_digest;
        chain[2].signature = fixed.signature;
        // Also fix author_pubkey and prev to make signature valid but chain hash wrong
        // Actually just set prev_entry_hash to something wrong while keeping valid sig
        // Rebuild entry[2] with wrong prev hash
        let bad_prev = "badc0ffe".repeat(8);
        chain[2] = SignedLedgerEntry::new(&bad_prev, b"payload-2", 2, &key);
        let result = verify_chain(&chain, &key.verifying_key());
        assert_eq!(result, Err(ChainError::BrokenChain(2)));
    }

    #[test]
    fn test_wrong_key_rejected() {
        let key_a = gen_key();
        let key_b = gen_key();
        let entry = SignedLedgerEntry::new(&"0".repeat(64), b"hello", 0, &key_a);
        assert!(entry.verify(&key_b.verifying_key()).is_err());
    }
}
