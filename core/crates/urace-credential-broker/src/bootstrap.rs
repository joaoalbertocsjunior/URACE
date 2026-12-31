//! Master-key bootstrap. Argon2id KDF seeds a 32-byte `MasterKey` from a
//! passphrase + persisted salt. The sealed root (salt + KDF params) is
//! safe-to-persist; the passphrase itself never touches disk.

use crate::errors::BrokerError;
use argon2::{Algorithm, Argon2, Params, Version};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// 32-byte key material under a zeroize guard.
pub struct MasterKey(pub Zeroizing<[u8; 32]>);

impl std::fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("MasterKey").field(&"[REDACTED]").finish()
    }
}

impl MasterKey {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Argon2id parameters carried alongside the salt so recovery is portable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Argon2Params {
    /// Memory cost in KiB. Default 64 MiB.
    pub m_cost: u32,
    /// Time cost (iterations). Default 3.
    pub t_cost: u32,
    /// Parallelism. Default 1.
    pub p_cost: u32,
}

impl Default for Argon2Params {
    fn default() -> Self {
        Self {
            m_cost: 65_536,
            t_cost: 3,
            p_cost: 1,
        }
    }
}

/// Persisted bootstrap root. Safe to write to disk — holds no secret material.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SealedRoot {
    /// Format version. Bump on wire-break changes.
    pub version: u32,
    /// 16-byte random salt, hex-encoded.
    pub salt_hex: String,
    pub params: Argon2Params,
}

impl SealedRoot {
    pub fn new_random(params: Argon2Params) -> Self {
        let mut salt = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut salt);
        Self {
            version: 1,
            salt_hex: hex::encode(salt),
            params,
        }
    }
}

/// Derive a 32-byte master key from passphrase + sealed root.
pub fn derive_master_key(passphrase: &str, root: &SealedRoot) -> Result<MasterKey, BrokerError> {
    let salt = hex::decode(&root.salt_hex).map_err(|e| BrokerError::KdfFailure(e.to_string()))?;
    let params = Params::new(
        root.params.m_cost,
        root.params.t_cost,
        root.params.p_cost,
        Some(32),
    )
    .map_err(|e| BrokerError::KdfFailure(e.to_string()))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(passphrase.as_bytes(), &salt, out.as_mut())
        .map_err(|e| BrokerError::KdfFailure(e.to_string()))?;
    Ok(MasterKey(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_passphrase_same_salt_same_key() {
        let root = SealedRoot::new_random(Argon2Params {
            m_cost: 8192,
            t_cost: 2,
            p_cost: 1,
        });
        let k1 = derive_master_key("pass", &root).unwrap();
        let k2 = derive_master_key("pass", &root).unwrap();
        assert_eq!(k1.as_bytes(), k2.as_bytes());
    }

    #[test]
    fn different_passphrases_different_keys() {
        let root = SealedRoot::new_random(Argon2Params {
            m_cost: 8192,
            t_cost: 2,
            p_cost: 1,
        });
        let k1 = derive_master_key("pass-a", &root).unwrap();
        let k2 = derive_master_key("pass-b", &root).unwrap();
        assert_ne!(k1.as_bytes(), k2.as_bytes());
    }

    #[test]
    fn master_key_debug_is_redacted() {
        let root = SealedRoot::new_random(Argon2Params {
            m_cost: 8192,
            t_cost: 2,
            p_cost: 1,
        });
        let k = derive_master_key("secret-pass", &root).unwrap();
        let dbg = format!("{:?}", k);
        assert!(dbg.contains("[REDACTED]"));
        assert!(!dbg.contains("secret"));
    }
}
