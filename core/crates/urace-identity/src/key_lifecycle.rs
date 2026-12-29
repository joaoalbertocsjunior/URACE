//! Key rotation and lifecycle management.
//!
//! Invariants (from CLAUDE.md / runtime/urace/CLAUDE.md):
//! - Key rotation MUST invalidate old signatures; `is_valid_key` returns false for Rotated/Revoked.
//! - Key storage MUST NOT be plaintext — AES-256-GCM via `urace-crypto::aes_gcm` for persistent export.
//! - `except Exception: pass` / silent swallowing is forbidden on this path.

use parking_lot::RwLock;
use rand_core::{CryptoRng, RngCore};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use thiserror::Error;
use tracing::{info, warn};
use urace_crypto::{aes_decrypt, aes_encrypt, Keypair};
use zeroize::Zeroizing;

/// Default maximum key age before rotation is mandatory (90 days).
pub const DEFAULT_KEY_ROTATION_INTERVAL_SECS: u64 = 90 * 24 * 3_600; // 7_776_000s

/// Warning threshold: warn when key is within this many days of mandatory rotation.
pub const KEY_ROTATION_WARNING_DAYS: u64 = 14;

/// Result of a rotation policy check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RotationPolicyResult {
    /// Key is within its valid age window.
    Ok,
    /// Key is approaching expiry; operator should plan rotation.
    WarningSoon { days_remaining: u64 },
    /// Key is overdue for rotation; signing is blocked.
    OverdueBlock { days_overdue: u64 },
}

/// Mandatory key rotation policy.
///
/// When configured and attached to a `KeyStore`, signing calls on keys that
/// have exceeded `max_key_age_secs` will be blocked with `KeyError::RotationOverdue`.
#[derive(Debug, Clone)]
pub struct RotationPolicy {
    max_key_age_secs: u64,
    warning_threshold_secs: u64,
}

impl RotationPolicy {
    /// Create a new rotation policy.
    ///
    /// - `max_key_age_secs`: Keys older than this are overdue and blocked.
    pub fn new(max_key_age_secs: u64) -> Self {
        RotationPolicy {
            max_key_age_secs,
            warning_threshold_secs: KEY_ROTATION_WARNING_DAYS * 24 * 3_600,
        }
    }

    pub fn default_policy() -> Self {
        Self::new(DEFAULT_KEY_ROTATION_INTERVAL_SECS)
    }

    /// Check the age of a `KeyRecord` against this policy.
    ///
    /// `created_at_unix_str`: the key's creation timestamp as a Unix second string.
    /// `now_unix`: current Unix time in seconds.
    pub fn check(&self, created_at_unix_str: &str, now_unix: u64) -> RotationPolicyResult {
        let created: u64 = created_at_unix_str.trim().parse().unwrap_or(0);
        let age_secs = now_unix.saturating_sub(created);

        if age_secs >= self.max_key_age_secs {
            let days_overdue = (age_secs - self.max_key_age_secs) / 86_400;
            return RotationPolicyResult::OverdueBlock { days_overdue };
        }

        let remaining = self.max_key_age_secs - age_secs;
        if remaining <= self.warning_threshold_secs {
            let days_remaining = remaining / 86_400;
            return RotationPolicyResult::WarningSoon { days_remaining };
        }

        RotationPolicyResult::Ok
    }
}

/// Errors emitted by KeyStore operations.
#[derive(Debug, Error)]
pub enum KeyError {
    #[error("key not found: {0}")]
    NotFound(String),
    #[error("key already revoked: {0}")]
    AlreadyRevoked(String),
    #[error("key is not active (already rotated or revoked): {0}")]
    NotActive(String),
    #[error("AES-GCM decryption failed — wrong encryption key or corrupt blob")]
    DecryptionFailed,
    #[error("serialization error: {0}")]
    Serialization(String),
    #[error("invalid key seed length in blob")]
    InvalidSeedLength,
    #[error("key rotation overdue by {0} days; rotate this key before signing")]
    RotationOverdue(u64),
}

/// Lifecycle state of a managed key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "state")]
pub enum KeyState {
    Active,
    Rotated { rotated_at: String },
    Revoked { revoked_at: String },
}

/// A record describing one managed Ed25519 keypair.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyRecord {
    pub key_id: String,
    pub public_key_hex: String,
    pub state: KeyState,
    pub created_at: String,
}

fn now_iso() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{secs}")
}

fn new_uuid() -> String {
    use rand::Rng;
    // Generate a UUID v4-shaped string using random bytes.
    let mut rng = rand::thread_rng();
    let b: [u8; 16] = rng.gen();
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
        u16::from_be_bytes([b[4], b[5]]),
        (u16::from_be_bytes([b[6], b[7]]) & 0x0fff) | 0x4000,
        (u16::from_be_bytes([b[8], b[9]]) & 0x3fff) | 0x8000,
        {
            let hi = u16::from_be_bytes([b[10], b[11]]) as u64;
            let lo = u32::from_be_bytes([b[12], b[13], b[14], b[15]]) as u64;
            (hi << 32) | lo
        }
    )
}

/// In-memory key store.  Keypairs are stored in memory; persistent export is always encrypted.
pub struct KeyStore {
    // Maps key_id → (KeyRecord, Keypair)
    store: RwLock<HashMap<String, (KeyRecord, Keypair)>>,
    /// Optional rotation policy. When set, `sign()` will be blocked for keys
    /// that are overdue according to the policy.
    rotation_policy: Option<RotationPolicy>,
}

impl Default for KeyStore {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyStore {
    pub fn new() -> Self {
        KeyStore {
            store: RwLock::new(HashMap::new()),
            rotation_policy: None,
        }
    }

    /// Create a KeyStore with a mandatory rotation policy.
    pub fn with_rotation_policy(policy: RotationPolicy) -> Self {
        KeyStore {
            store: RwLock::new(HashMap::new()),
            rotation_policy: Some(policy),
        }
    }

    /// Generate a fresh Ed25519 keypair, record it as Active, return the KeyRecord.
    pub fn generate<R: RngCore + CryptoRng>(&self, rng: &mut R) -> KeyRecord {
        let keypair = Keypair::generate(rng);
        let key_id = new_uuid();
        let public_key_hex = hex::encode(keypair.public_key_bytes());
        let record = KeyRecord {
            key_id: key_id.clone(),
            public_key_hex,
            state: KeyState::Active,
            created_at: now_iso(),
        };
        self.store
            .write()
            .insert(key_id.clone(), (record.clone(), keypair));
        info!(key_id = %key_id, "key generated");
        record
    }

    /// Rotate a key: mark old key Rotated, generate a new Active key.
    /// Returns the new KeyRecord.
    /// Old signatures become invalid — `is_valid_key(old_key_id)` will return false.
    pub fn rotate<R: RngCore + CryptoRng>(
        &self,
        key_id: &str,
        rng: &mut R,
    ) -> Result<KeyRecord, KeyError> {
        let new_record = {
            let mut guard = self.store.write();
            let (record, _keypair) = guard
                .get_mut(key_id)
                .ok_or_else(|| KeyError::NotFound(key_id.to_string()))?;

            match &record.state {
                KeyState::Active => {}
                KeyState::Revoked { .. } => {
                    return Err(KeyError::AlreadyRevoked(key_id.to_string()));
                }
                KeyState::Rotated { .. } => {
                    return Err(KeyError::NotActive(key_id.to_string()));
                }
            }

            record.state = KeyState::Rotated {
                rotated_at: now_iso(),
            };
            info!(old_key_id = %key_id, "key rotated — old signatures invalidated");

            // Generate new keypair inside the write lock so there's no race.
            let new_keypair = Keypair::generate(rng);
            let new_key_id = new_uuid();
            let new_public_key_hex = hex::encode(new_keypair.public_key_bytes());
            let new_rec = KeyRecord {
                key_id: new_key_id.clone(),
                public_key_hex: new_public_key_hex,
                state: KeyState::Active,
                created_at: now_iso(),
            };
            guard.insert(new_key_id, (new_rec.clone(), new_keypair));
            new_rec
        };
        Ok(new_record)
    }

    /// Revoke a key — it can no longer be used for signing or export.
    pub fn revoke(&self, key_id: &str) -> Result<(), KeyError> {
        let mut guard = self.store.write();
        let (record, _keypair) = guard
            .get_mut(key_id)
            .ok_or_else(|| KeyError::NotFound(key_id.to_string()))?;

        if let KeyState::Revoked { .. } = &record.state {
            return Err(KeyError::AlreadyRevoked(key_id.to_string()));
        }
        record.state = KeyState::Revoked {
            revoked_at: now_iso(),
        };
        warn!(key_id = %key_id, "key revoked");
        Ok(())
    }

    /// Returns true only for Active keys — Rotated and Revoked keys always return false.
    pub fn is_valid_key(&self, key_id: &str) -> bool {
        let guard = self.store.read();
        guard
            .get(key_id)
            .map(|(rec, _)| matches!(rec.state, KeyState::Active))
            .unwrap_or(false)
    }

    /// Export the Ed25519 seed of `key_id`, AES-256-GCM encrypted with `encryption_key`.
    /// Format: `nonce(12) || ciphertext(32) || tag(16)` — produced by `urace_crypto::aes_encrypt`.
    pub fn export_encrypted<R: RngCore + CryptoRng>(
        &self,
        key_id: &str,
        encryption_key: &[u8; 32],
        rng: &mut R,
    ) -> Result<Vec<u8>, KeyError> {
        let guard = self.store.read();
        let (record, keypair) = guard
            .get(key_id)
            .ok_or_else(|| KeyError::NotFound(key_id.to_string()))?;

        if let KeyState::Revoked { .. } = &record.state {
            return Err(KeyError::AlreadyRevoked(key_id.to_string()));
        }

        let seed: Zeroizing<[u8; 32]> = keypair.to_seed();
        let blob = aes_encrypt(encryption_key, seed.as_ref(), rng);
        Ok(blob)
    }

    /// Import an encrypted key blob produced by `export_encrypted`.
    /// Decrypts, reconstructs the keypair, registers it as Active.
    pub fn import_encrypted<R: RngCore + CryptoRng>(
        &self,
        blob: &[u8],
        encryption_key: &[u8; 32],
        rng: &mut R,
    ) -> Result<KeyRecord, KeyError> {
        let plaintext =
            aes_decrypt(encryption_key, blob).map_err(|_| KeyError::DecryptionFailed)?;

        if plaintext.len() != 32 {
            return Err(KeyError::InvalidSeedLength);
        }

        let mut seed = Zeroizing::new([0u8; 32]);
        seed.copy_from_slice(&plaintext);
        let _ = rng; // rng not needed for deterministic import, kept for API symmetry

        let keypair = Keypair::from_seed(&seed);
        let key_id = new_uuid();
        let public_key_hex = hex::encode(keypair.public_key_bytes());
        let record = KeyRecord {
            key_id: key_id.clone(),
            public_key_hex,
            state: KeyState::Active,
            created_at: now_iso(),
        };
        self.store
            .write()
            .insert(key_id.clone(), (record.clone(), keypair));
        info!(key_id = %key_id, "key imported from encrypted blob");
        Ok(record)
    }

    /// Retrieve a copy of a KeyRecord (without the private key).
    pub fn get(&self, key_id: &str) -> Option<KeyRecord> {
        self.store.read().get(key_id).map(|(r, _)| r.clone())
    }

    /// List all KeyRecords currently held (no private key material).
    pub fn list(&self) -> Vec<KeyRecord> {
        self.store.read().values().map(|(r, _)| r.clone()).collect()
    }

    /// Persist all keys to `path` as an AES-256-GCM encrypted JSONL file.
    ///
    /// Each line is a JSON object with fields: `key_id`, `public_key_hex`,
    /// `state`, `created_at`, and `encrypted_seed_hex` (hex-encoded ciphertext).
    /// The file can be loaded back with `KeyStore::load`.
    ///
    /// Revoked keys are skipped — they cannot be re-imported and carry no signing value.
    pub fn persist<R: RngCore + CryptoRng>(
        &self,
        path: &Path,
        encryption_key: &[u8; 32],
        rng: &mut R,
    ) -> Result<(), KeyError> {
        use std::io::Write;
        let guard = self.store.read();
        let tmp = path.with_extension("jsonl.tmp");
        let mut file =
            std::fs::File::create(&tmp).map_err(|e| KeyError::Serialization(e.to_string()))?;
        for (key_id, (record, keypair)) in guard.iter() {
            if matches!(record.state, KeyState::Revoked { .. }) {
                continue;
            }
            let seed: Zeroizing<[u8; 32]> = keypair.to_seed();
            let blob = aes_encrypt(encryption_key, seed.as_ref(), rng);
            let entry = serde_json::json!({
                "key_id": key_id,
                "public_key_hex": record.public_key_hex,
                "state": record.state,
                "created_at": record.created_at,
                "encrypted_seed_hex": hex::encode(&blob),
            });
            let line = serde_json::to_string(&entry)
                .map_err(|e| KeyError::Serialization(e.to_string()))?;
            writeln!(file, "{}", line).map_err(|e| KeyError::Serialization(e.to_string()))?;
        }
        drop(file);
        std::fs::rename(&tmp, path).map_err(|e| KeyError::Serialization(e.to_string()))?;
        info!(path = %path.display(), keys = guard.len(), "keystore persisted");
        Ok(())
    }

    /// Load a keystore from an encrypted JSONL file produced by `persist`.
    ///
    /// Returns a new `KeyStore` with the rotation policy from `policy` applied.
    /// Keys whose `state` was `Rotated` are imported as-is (non-signing, metadata only).
    pub fn load(
        path: &Path,
        encryption_key: &[u8; 32],
        policy: Option<RotationPolicy>,
    ) -> Result<Self, KeyError> {
        let content =
            std::fs::read_to_string(path).map_err(|e| KeyError::Serialization(e.to_string()))?;
        let store = KeyStore {
            store: RwLock::new(HashMap::new()),
            rotation_policy: policy,
        };
        for (line_no, line) in content.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let entry: serde_json::Value = serde_json::from_str(line)
                .map_err(|e| KeyError::Serialization(format!("line {line_no}: {e}")))?;
            let key_id = entry["key_id"]
                .as_str()
                .ok_or_else(|| KeyError::Serialization(format!("line {line_no}: missing key_id")))?
                .to_owned();
            let public_key_hex = entry["public_key_hex"]
                .as_str()
                .ok_or_else(|| {
                    KeyError::Serialization(format!("line {line_no}: missing public_key_hex"))
                })?
                .to_owned();
            let state: KeyState = serde_json::from_value(entry["state"].clone())
                .map_err(|e| KeyError::Serialization(format!("line {line_no}: bad state: {e}")))?;
            let created_at = entry["created_at"]
                .as_str()
                .ok_or_else(|| {
                    KeyError::Serialization(format!("line {line_no}: missing created_at"))
                })?
                .to_owned();
            let seed_hex = entry["encrypted_seed_hex"].as_str().ok_or_else(|| {
                KeyError::Serialization(format!("line {line_no}: missing encrypted_seed_hex"))
            })?;
            let blob = hex::decode(seed_hex)
                .map_err(|e| KeyError::Serialization(format!("line {line_no}: bad hex: {e}")))?;
            let plaintext =
                aes_decrypt(encryption_key, &blob).map_err(|_| KeyError::DecryptionFailed)?;
            if plaintext.len() != 32 {
                return Err(KeyError::InvalidSeedLength);
            }
            let mut seed = Zeroizing::new([0u8; 32]);
            seed.copy_from_slice(&plaintext);
            let keypair = Keypair::from_seed(&seed);
            let record = KeyRecord {
                key_id: key_id.clone(),
                public_key_hex,
                state,
                created_at,
            };
            store.store.write().insert(key_id, (record, keypair));
        }
        let count = store.store.read().len();
        info!(path = %path.display(), keys = count, "keystore loaded");
        Ok(store)
    }

    /// Sign `msg` with the key identified by `key_id`.  Requires Active state.
    pub fn sign(&self, key_id: &str, msg: &[u8]) -> Result<[u8; 64], KeyError> {
        let guard = self.store.read();
        let (record, keypair) = guard
            .get(key_id)
            .ok_or_else(|| KeyError::NotFound(key_id.to_string()))?;
        if !matches!(record.state, KeyState::Active) {
            return Err(KeyError::NotActive(key_id.to_string()));
        }
        // Check rotation policy if configured.
        if let Some(ref policy) = self.rotation_policy {
            use std::time::{SystemTime, UNIX_EPOCH};
            let now_unix = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            match policy.check(&record.created_at, now_unix) {
                RotationPolicyResult::OverdueBlock { days_overdue } => {
                    warn!(key_id = %key_id, days_overdue = days_overdue, "signing blocked: key rotation overdue");
                    return Err(KeyError::RotationOverdue(days_overdue));
                }
                RotationPolicyResult::WarningSoon { days_remaining } => {
                    warn!(key_id = %key_id, days_remaining = days_remaining, "key rotation warning: rotate soon");
                }
                RotationPolicyResult::Ok => {}
            }
        }
        Ok(keypair.sign(msg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    fn rng() -> StdRng {
        StdRng::seed_from_u64(42)
    }

    #[test]
    fn generate_and_valid() {
        let store = KeyStore::new();
        let rec = store.generate(&mut rng());
        assert!(store.is_valid_key(&rec.key_id));
        assert!(matches!(rec.state, KeyState::Active));
    }

    #[test]
    fn rotate_invalidates_old_key() {
        let store = KeyStore::new();
        let old = store.generate(&mut rng());
        let new = store.rotate(&old.key_id, &mut rng()).unwrap();

        // Old key must be invalid after rotation.
        assert!(!store.is_valid_key(&old.key_id));
        // New key must be valid.
        assert!(store.is_valid_key(&new.key_id));

        let old_rec = store.get(&old.key_id).unwrap();
        assert!(matches!(old_rec.state, KeyState::Rotated { .. }));
    }

    #[test]
    fn rotate_twice_on_same_key_fails() {
        let store = KeyStore::new();
        let old = store.generate(&mut rng());
        store.rotate(&old.key_id, &mut rng()).unwrap();
        let err = store.rotate(&old.key_id, &mut rng()).unwrap_err();
        assert!(matches!(err, KeyError::NotActive(_)));
    }

    #[test]
    fn revoke_invalidates_key() {
        let store = KeyStore::new();
        let rec = store.generate(&mut rng());
        store.revoke(&rec.key_id).unwrap();
        assert!(!store.is_valid_key(&rec.key_id));
    }

    #[test]
    fn revoke_already_revoked_fails() {
        let store = KeyStore::new();
        let rec = store.generate(&mut rng());
        store.revoke(&rec.key_id).unwrap();
        assert!(matches!(
            store.revoke(&rec.key_id),
            Err(KeyError::AlreadyRevoked(_))
        ));
    }

    #[test]
    fn export_import_roundtrip() {
        let store = KeyStore::new();
        let enc_key = b"urace-test-enc-key-32bytes-pad!!";
        let old = store.generate(&mut rng());

        let blob = store
            .export_encrypted(&old.key_id, enc_key, &mut rng())
            .unwrap();
        let new_rec = store.import_encrypted(&blob, enc_key, &mut rng()).unwrap();

        // Both should produce the same public key.
        assert_eq!(old.public_key_hex, new_rec.public_key_hex);
    }

    #[test]
    fn export_wrong_key_fails() {
        let store = KeyStore::new();
        let rec = store.generate(&mut rng());
        let enc_key = b"urace-test-enc-key-32bytes-pad!!";
        let blob = store
            .export_encrypted(&rec.key_id, enc_key, &mut rng())
            .unwrap();

        let bad_key = b"bad-enc-key-32bytes-padding-here";
        assert!(matches!(
            store.import_encrypted(&blob, bad_key, &mut rng()),
            Err(KeyError::DecryptionFailed)
        ));
    }

    #[test]
    fn sign_rotated_key_fails() {
        let store = KeyStore::new();
        let old = store.generate(&mut rng());
        store.rotate(&old.key_id, &mut rng()).unwrap();
        assert!(matches!(
            store.sign(&old.key_id, b"msg"),
            Err(KeyError::NotActive(_))
        ));
    }

    #[test]
    fn not_found_error() {
        let store = KeyStore::new();
        assert!(matches!(
            store.rotate("nonexistent", &mut rng()),
            Err(KeyError::NotFound(_))
        ));
        assert!(matches!(
            store.revoke("nonexistent"),
            Err(KeyError::NotFound(_))
        ));
    }

    // ── Rotation policy tests ─────────────────────────────────────────────────

    #[test]
    fn rotation_policy_ok_for_fresh_key() {
        let policy = RotationPolicy::new(DEFAULT_KEY_ROTATION_INTERVAL_SECS);
        let now = 1_000_000u64;
        let created = (now - 1_000).to_string(); // 1000 seconds old
        let r = policy.check(&created, now);
        assert_eq!(r, RotationPolicyResult::Ok);
    }

    #[test]
    fn rotation_policy_warns_near_expiry() {
        let policy = RotationPolicy::new(DEFAULT_KEY_ROTATION_INTERVAL_SECS);
        // Use a large enough `now` to avoid underflow: DEFAULT_KEY_ROTATION_INTERVAL_SECS = 7_776_000s
        let now = 100_000_000u64;
        // Key is 10 days before the deadline (90 - 10 = 80 days old, within 14-day warning)
        let age_secs = DEFAULT_KEY_ROTATION_INTERVAL_SECS - (10 * 86_400);
        let created = (now - age_secs).to_string();
        let r = policy.check(&created, now);
        assert!(
            matches!(r, RotationPolicyResult::WarningSoon { days_remaining } if days_remaining <= 14)
        );
    }

    #[test]
    fn rotation_policy_blocks_overdue_key() {
        let policy = RotationPolicy::new(DEFAULT_KEY_ROTATION_INTERVAL_SECS);
        // Use a large enough `now` to avoid underflow: 100 days = 8_640_000s
        let now = 100_000_000u64;
        // Key is 100 days old (10 days overdue for 90-day policy)
        let age_secs = 100 * 86_400u64;
        let created = (now - age_secs).to_string();
        let r = policy.check(&created, now);
        assert!(
            matches!(r, RotationPolicyResult::OverdueBlock { days_overdue } if days_overdue >= 10)
        );
    }

    #[test]
    fn keystore_with_policy_blocks_overdue_signing() {
        // Create a KeyStore with a 1-second rotation policy (immediately overdue after 1s)
        let policy = RotationPolicy::new(1);
        let store = KeyStore::with_rotation_policy(policy);
        let rec = store.generate(&mut rng());
        // Sleep a bit to let key age
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let result = store.sign(&rec.key_id, b"hello");
        assert!(
            matches!(result, Err(KeyError::RotationOverdue(_))),
            "overdue signing should be blocked: {:?}",
            result
        );
    }

    #[test]
    fn keystore_without_policy_allows_old_key_signing() {
        let store = KeyStore::new(); // no policy
        let rec = store.generate(&mut rng());
        // Should sign fine regardless of key age
        let result = store.sign(&rec.key_id, b"hello");
        assert!(result.is_ok());
    }

    // ── Persist / load tests ──────────────────────────────────────────────────

    #[test]
    fn persist_and_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keystore.jsonl");
        let enc_key = b"urace-persist-enc-key-32bytes-!!";

        let store = KeyStore::new();
        let rec1 = store.generate(&mut rng());
        let _rec2 = store.generate(&mut rng());

        store.persist(&path, enc_key, &mut rng()).unwrap();
        assert!(path.exists(), "persist must create the file");

        let loaded = KeyStore::load(&path, enc_key, None).unwrap();
        assert_eq!(loaded.list().len(), 2, "loaded store must contain 2 keys");
        assert!(
            loaded.is_valid_key(&rec1.key_id),
            "key1 must be valid after reload"
        );
        // Verify signing still works after reload.
        let sig = loaded.sign(&rec1.key_id, b"test").unwrap();
        assert_eq!(sig.len(), 64);
    }

    #[test]
    fn persist_skips_revoked_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keystore.jsonl");
        let enc_key = b"urace-persist-enc-key-32bytes-!!";

        let store = KeyStore::new();
        let active = store.generate(&mut rng());
        let to_revoke = store.generate(&mut rng());
        store.revoke(&to_revoke.key_id).unwrap();

        store.persist(&path, enc_key, &mut rng()).unwrap();
        let loaded = KeyStore::load(&path, enc_key, None).unwrap();
        assert_eq!(loaded.list().len(), 1, "revoked key must not be persisted");
        assert!(loaded.is_valid_key(&active.key_id));
    }

    #[test]
    fn load_with_wrong_key_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keystore.jsonl");
        let enc_key = b"urace-persist-enc-key-32bytes-!!";
        let bad_key = b"wrong-enc-key-32bytes-padding-!!";

        let store = KeyStore::new();
        store.generate(&mut rng());
        store.persist(&path, enc_key, &mut rng()).unwrap();

        let result = KeyStore::load(&path, bad_key, None);
        assert!(matches!(result, Err(KeyError::DecryptionFailed)));
    }
}
