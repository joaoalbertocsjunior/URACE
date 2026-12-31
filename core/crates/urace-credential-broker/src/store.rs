//! At-rest encrypted record store (ChaCha20Poly1305).
//!
//! `EncryptedStore` keeps `(nonce, ciphertext)` per `CredentialId`. Opening
//! requires the matching `MasterKey` — a stolen store file alone is useless
//! without the passphrase or Shamir shares that reconstruct the master key.

use crate::bootstrap::MasterKey;
use crate::errors::BrokerError;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedRecord {
    pub version: u32,
    /// 12-byte nonce, hex-encoded.
    pub nonce_hex: String,
    /// Opaque ciphertext (includes Poly1305 tag), hex-encoded.
    pub ciphertext_hex: String,
}

/// In-memory encrypted-record store. Disk persistence is intentionally left to
/// consumers: they already own ledger / journal plumbing with the correct fsync
/// discipline. The store is content-addressed by `cred_id`.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct EncryptedStore {
    records: BTreeMap<String, EncryptedRecord>,
}

impl EncryptedStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn contains(&self, cred_id: &str) -> bool {
        self.records.contains_key(cred_id)
    }

    /// Seal `plaintext` under `master_key` and insert at `cred_id`.
    pub fn insert(
        &mut self,
        cred_id: &str,
        plaintext: &[u8],
        master_key: &MasterKey,
    ) -> Result<(), BrokerError> {
        let cipher = ChaCha20Poly1305::new(Key::from_slice(master_key.as_bytes()));
        let mut nonce_bytes = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ct = cipher
            .encrypt(nonce, plaintext)
            .map_err(|_| BrokerError::SealFailure)?;
        self.records.insert(
            cred_id.to_string(),
            EncryptedRecord {
                version: 1,
                nonce_hex: hex::encode(nonce_bytes),
                ciphertext_hex: hex::encode(ct),
            },
        );
        Ok(())
    }

    /// Open and return the plaintext for `cred_id`. Result is zeroized on drop.
    pub fn open(
        &self,
        cred_id: &str,
        master_key: &MasterKey,
    ) -> Result<Zeroizing<Vec<u8>>, BrokerError> {
        let rec = self
            .records
            .get(cred_id)
            .ok_or_else(|| BrokerError::NotFound(cred_id.to_string()))?;
        let cipher = ChaCha20Poly1305::new(Key::from_slice(master_key.as_bytes()));
        let nonce_bytes =
            hex::decode(&rec.nonce_hex).map_err(|_| BrokerError::SealFailure)?;
        if nonce_bytes.len() != 12 {
            return Err(BrokerError::SealFailure);
        }
        let ct =
            hex::decode(&rec.ciphertext_hex).map_err(|_| BrokerError::SealFailure)?;
        let pt = cipher
            .decrypt(Nonce::from_slice(&nonce_bytes), ct.as_ref())
            .map_err(|_| BrokerError::SealFailure)?;
        Ok(Zeroizing::new(pt))
    }

    pub fn remove(&mut self, cred_id: &str) -> Option<EncryptedRecord> {
        self.records.remove(cred_id)
    }

    /// Iterate cred_ids in sorted order (determinism-preserving).
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.records.keys().map(|s| s.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bootstrap::{derive_master_key, Argon2Params, SealedRoot};

    fn fast_root() -> SealedRoot {
        SealedRoot::new_random(Argon2Params {
            m_cost: 8192,
            t_cost: 2,
            p_cost: 1,
        })
    }

    #[test]
    fn roundtrip_insert_open() {
        let root = fast_root();
        let key = derive_master_key("p", &root).unwrap();
        let mut store = EncryptedStore::new();
        store.insert("cred-a", b"super-secret", &key).unwrap();
        let out = store.open("cred-a", &key).unwrap();
        assert_eq!(&out[..], b"super-secret");
    }

    #[test]
    fn wrong_key_fails_to_open() {
        let root_a = fast_root();
        let root_b = fast_root();
        let key_a = derive_master_key("p", &root_a).unwrap();
        let key_b = derive_master_key("p", &root_b).unwrap();
        let mut store = EncryptedStore::new();
        store.insert("cred-a", b"s", &key_a).unwrap();
        assert!(matches!(
            store.open("cred-a", &key_b),
            Err(BrokerError::SealFailure)
        ));
    }

    #[test]
    fn open_unknown_returns_not_found() {
        let root = fast_root();
        let key = derive_master_key("p", &root).unwrap();
        let store = EncryptedStore::new();
        assert!(matches!(
            store.open("missing", &key),
            Err(BrokerError::NotFound(_))
        ));
    }

    #[test]
    fn remove_deletes_record() {
        let root = fast_root();
        let key = derive_master_key("p", &root).unwrap();
        let mut store = EncryptedStore::new();
        store.insert("cred-a", b"x", &key).unwrap();
        assert!(store.contains("cred-a"));
        store.remove("cred-a").unwrap();
        assert!(!store.contains("cred-a"));
    }

    #[test]
    fn ids_sorted_for_determinism() {
        let root = fast_root();
        let key = derive_master_key("p", &root).unwrap();
        let mut store = EncryptedStore::new();
        store.insert("b", b"1", &key).unwrap();
        store.insert("a", b"2", &key).unwrap();
        store.insert("c", b"3", &key).unwrap();
        let ids: Vec<&str> = store.ids().collect();
        assert_eq!(ids, vec!["a", "b", "c"]);
    }
}
