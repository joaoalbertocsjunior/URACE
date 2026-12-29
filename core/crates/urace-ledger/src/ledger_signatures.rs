//! Asymmetric Ed25519 signatures over ledger entries for independent third-party verifiability.

use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
use sha2::Digest;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// sign_entry — typed-array API (CHAIN-1 Wave 11)
// ---------------------------------------------------------------------------

/// Build and sign a new ledger entry from raw byte arrays.
/// Returns a `SignedLedgerEntry` whose chain hash and signature are over the
/// canonical JSON of the struct (signature field zeroed before hashing).
pub fn sign_entry(
    entry_id: &str,
    prev_hash: &[u8; 32],
    timestamp_ms: u64,
    payload_digest: &[u8; 32],
    signing_key: &SigningKey,
) -> SignedLedgerEntry {
    let author_pubkey = hex::encode(signing_key.verifying_key().to_bytes());
    let mut entry = SignedLedgerEntry {
        entry_id: entry_id.to_owned(),
        prev_entry_hash: hex::encode(prev_hash),
        timestamp_ms,
        payload_digest: hex::encode(payload_digest),
        author_pubkey,
        sequence: 0,
        signature: String::new(),
    };
    let canonical = entry.canonical_bytes();
    let sig: ed25519_dalek::Signature = signing_key.sign(&canonical);
    entry.signature = hex::encode(sig.to_bytes());
    entry
}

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
        let sig_bytes =
            hex::decode(&self.signature).map_err(|_| SignatureError::SignatureInvalid)?;
        let sig_arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| SignatureError::SignatureInvalid)?;
        let sig = ed25519_dalek::Signature::from_bytes(&sig_arr);
        let canonical = self.canonical_bytes();
        author_key
            .verify(&canonical, &sig)
            .map_err(|_| SignatureError::SignatureInvalid)
    }

    fn canonical_bytes(&self) -> Vec<u8> {
        let mut c = self.clone();
        c.signature = String::new();
        serde_json::to_vec(&c).unwrap_or_default()
    }
}

/// Verify a chain of signed entries: each entry's prev_entry_hash must match SHA-256 of previous.
pub fn verify_chain(
    entries: &[SignedLedgerEntry],
    author_key: &VerifyingKey,
) -> Result<(), ChainError> {
    for (i, entry) in entries.iter().enumerate() {
        entry
            .verify(author_key)
            .map_err(|_| ChainError::InvalidSignature(i))?;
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
    /// Named-field variant for CHAIN-1: signature verification failed on this entry.
    SignatureInvalid {
        entry_id: String,
    },
    /// Named-field variant for CHAIN-1: prev_entry_hash link is broken at this entry.
    ChainBroken {
        entry_id: String,
    },
}

/// Like `verify_chain` but returns `ChainError` with named `entry_id` fields (CHAIN-1).
pub fn verify_chain_entries(
    entries: &[SignedLedgerEntry],
    author_key: &VerifyingKey,
) -> Result<(), ChainError> {
    for (i, entry) in entries.iter().enumerate() {
        entry
            .verify(author_key)
            .map_err(|_| ChainError::SignatureInvalid {
                entry_id: entry.entry_id.clone(),
            })?;
        if i > 0 {
            let prev_bytes = serde_json::to_vec(&entries[i - 1]).unwrap_or_default();
            let expected_prev_hash = hex::encode(sha2::Sha256::digest(&prev_bytes));
            if entry.prev_entry_hash != expected_prev_hash {
                return Err(ChainError::ChainBroken {
                    entry_id: entry.entry_id.clone(),
                });
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// LedgerVerifier — dual-mode Ed25519 / HMAC-legacy verification (CHAIN-5)
// ---------------------------------------------------------------------------

/// Which signature scheme was detected on a ledger entry.
#[derive(Debug, Clone, PartialEq)]
pub enum SignatureScheme {
    Ed25519,
    HmacLegacy,
}

/// Unified error type for `LedgerVerifier`.
#[derive(Debug, PartialEq)]
pub enum LedgerSigError {
    /// Entry uses Ed25519 but no Ed25519 verifying key was configured.
    NoEd25519Key,
    /// Entry uses HMAC but no HMAC secret was configured.
    NoHmacSecret,
    /// Ed25519 signature verification failed.
    Ed25519Invalid,
    /// HMAC verification failed (constant-time mismatch).
    HmacInvalid,
    /// The `sig` field is malformed or uses an unknown scheme prefix.
    MalformedSignature,
}

impl std::fmt::Display for LedgerSigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoEd25519Key => write!(f, "no Ed25519 verifying key configured"),
            Self::NoHmacSecret => write!(f, "no HMAC secret configured"),
            Self::Ed25519Invalid => write!(f, "Ed25519 signature invalid"),
            Self::HmacInvalid => write!(f, "HMAC verification failed"),
            Self::MalformedSignature => write!(f, "malformed or unknown signature scheme"),
        }
    }
}

/// A `SignedLedgerEntry` annotated with the detected scheme, used for unified verification.
/// The `sig` field encoding:
///   - Ed25519: `"ed25519:<64-byte-hex>"`
///   - HMAC-legacy: `"hmac:<32-byte-hex>"` or bare hex (entries written before this migration)
pub struct AnnotatedEntry<'a> {
    pub entry: &'a SignedLedgerEntry,
    pub scheme: SignatureScheme,
}

/// Verifies both legacy HMAC entries and new Ed25519 entries.
///
/// Construct with `new_ed25519` for Ed25519-only nodes or `new_dual` for
/// nodes that must also verify pre-migration HMAC entries.
pub struct LedgerVerifier {
    ed25519_key: Option<VerifyingKey>,
    hmac_secret: Option<[u8; 32]>,
}

impl LedgerVerifier {
    /// Ed25519-only verifier. HMAC entries will return `LedgerSigError::NoHmacSecret`.
    pub fn new_ed25519(key: VerifyingKey) -> Self {
        Self {
            ed25519_key: Some(key),
            hmac_secret: None,
        }
    }

    /// Dual-mode verifier: can verify both Ed25519 and legacy HMAC entries.
    pub fn new_dual(key: VerifyingKey, hmac_secret: [u8; 32]) -> Self {
        Self {
            ed25519_key: Some(key),
            hmac_secret: Some(hmac_secret),
        }
    }

    /// HMAC-only verifier (for tooling that only needs legacy verification).
    pub fn new_hmac_legacy(hmac_secret: [u8; 32]) -> Self {
        Self {
            ed25519_key: None,
            hmac_secret: Some(hmac_secret),
        }
    }

    /// Detect the scheme from the `signature` field and verify accordingly.
    ///
    /// Scheme detection:
    /// - Prefix `"ed25519:"` → Ed25519
    /// - Prefix `"hmac:"` or bare hex (no colon) → HMAC-legacy
    pub fn detect_and_verify(&self, entry: &SignedLedgerEntry) -> Result<(), LedgerSigError> {
        let scheme = detect_scheme(&entry.signature);
        match scheme {
            SignatureScheme::Ed25519 => {
                let key = self
                    .ed25519_key
                    .as_ref()
                    .ok_or(LedgerSigError::NoEd25519Key)?;
                // Strip the "ed25519:" prefix and re-use SignedLedgerEntry::verify.
                // The signature stored in the entry already has the prefix; we need to
                // temporarily remove it for the underlying verify call.
                let mut e = entry.clone();
                e.signature = entry
                    .signature
                    .strip_prefix("ed25519:")
                    .ok_or(LedgerSigError::MalformedSignature)?
                    .to_owned();
                e.verify(key).map_err(|_| LedgerSigError::Ed25519Invalid)
            }
            SignatureScheme::HmacLegacy => {
                let secret = self
                    .hmac_secret
                    .as_ref()
                    .ok_or(LedgerSigError::NoHmacSecret)?;
                // The HMAC is over canonical JSON of the entry fields (payload_digest used as
                // the payload).  We reconstruct the same canonical bytes that the journal uses.
                let hmac_hex = entry
                    .signature
                    .strip_prefix("hmac:")
                    .unwrap_or(&entry.signature);
                verify_hmac_entry(entry, secret, hmac_hex)
            }
        }
    }
}

/// Detect signature scheme from the signature field value.
pub fn detect_scheme(sig: &str) -> SignatureScheme {
    if sig.starts_with("ed25519:") {
        SignatureScheme::Ed25519
    } else {
        SignatureScheme::HmacLegacy
    }
}

/// Verify an HMAC-signed `SignedLedgerEntry` where the HMAC covers the entry's
/// canonical JSON (signature field zeroed / stripped of prefix).
fn verify_hmac_entry(
    entry: &SignedLedgerEntry,
    secret: &[u8; 32],
    hmac_hex: &str,
) -> Result<(), LedgerSigError> {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    type HmacSha256 = Hmac<Sha256>;

    // Build canonical bytes: clone entry, zero the signature field.
    let mut canonical_entry = entry.clone();
    canonical_entry.signature = String::new();
    let canonical = serde_json::to_vec(&canonical_entry).unwrap_or_default();

    let mut mac =
        HmacSha256::new_from_slice(secret).map_err(|_| LedgerSigError::MalformedSignature)?;
    mac.update(&canonical);
    let expected = hex::encode(mac.finalize().into_bytes());

    // Constant-time comparison.
    if !constant_time_eq_str(&expected, hmac_hex) {
        return Err(LedgerSigError::HmacInvalid);
    }
    Ok(())
}

fn constant_time_eq_str(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.as_bytes().iter().zip(b.as_bytes().iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Build an HMAC-signed `SignedLedgerEntry` from canonical entry fields.
/// Used by `Journal` when no Ed25519 key is configured (legacy path).
pub fn sign_entry_hmac(
    entry_id: &str,
    prev_hash: &[u8; 32],
    timestamp_ms: u64,
    payload_digest: &[u8; 32],
    sequence: u64,
    hmac_secret: &[u8; 32],
) -> SignedLedgerEntry {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    type HmacSha256 = Hmac<Sha256>;

    let author_pubkey = hex::encode(hmac_secret); // legacy: encode secret as "pubkey"
    let mut entry = SignedLedgerEntry {
        entry_id: entry_id.to_owned(),
        prev_entry_hash: hex::encode(prev_hash),
        timestamp_ms,
        payload_digest: hex::encode(payload_digest),
        author_pubkey,
        sequence,
        signature: String::new(),
    };
    // Canonical bytes with signature zeroed.
    let canonical = serde_json::to_vec(&entry).unwrap_or_default();
    let mut mac = HmacSha256::new_from_slice(hmac_secret).expect("valid key");
    mac.update(&canonical);
    let hmac_hex = hex::encode(mac.finalize().into_bytes());
    entry.signature = format!("hmac:{hmac_hex}");
    entry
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

    // -----------------------------------------------------------------------
    // CHAIN-1 Wave 11: sign_entry + verify_chain_entries
    // -----------------------------------------------------------------------

    #[test]
    fn test_sign_entry_roundtrip() {
        let key = gen_key();
        let prev_hash = [0u8; 32];
        let payload_digest = sha2::Sha256::digest(b"test-payload").into();
        let entry = sign_entry("entry-1", &prev_hash, 1_000_000, &payload_digest, &key);
        assert!(entry.verify(&key.verifying_key()).is_ok());
        assert_eq!(entry.entry_id, "entry-1");
        assert_eq!(entry.prev_entry_hash, hex::encode(prev_hash));
    }

    #[test]
    fn test_chain_1_three_entry_chain_passes() {
        let key = gen_key();
        let chain = build_chain(3, &key);
        assert!(verify_chain_entries(&chain, &key.verifying_key()).is_ok());
    }

    #[test]
    fn test_chain_1_tampered_payload_digest_fails() {
        let key = gen_key();
        let mut chain = build_chain(3, &key);
        // tamper payload_digest on entry[1] without re-signing — signature becomes invalid
        chain[1].payload_digest = hex::encode([0xdeu8; 32]);
        let result = verify_chain_entries(&chain, &key.verifying_key());
        assert!(matches!(result, Err(ChainError::SignatureInvalid { .. })));
    }

    #[test]
    fn test_chain_1_broken_prev_hash_fails() {
        let key = gen_key();
        let mut chain = build_chain(3, &key);
        // rebuild entry[2] with a wrong prev_hash but valid signature
        chain[2] = SignedLedgerEntry::new(&"badc0ffe".repeat(8), b"payload-2", 2, &key);
        let result = verify_chain_entries(&chain, &key.verifying_key());
        assert!(matches!(result, Err(ChainError::ChainBroken { .. })));
    }

    // -----------------------------------------------------------------------
    // CHAIN-5: LedgerVerifier dual-mode tests
    // -----------------------------------------------------------------------

    fn make_ed25519_entry(key: &SigningKey) -> SignedLedgerEntry {
        let prev_hash = [0u8; 32];
        let payload_digest: [u8; 32] = sha2::Sha256::digest(b"test-payload").into();
        let entry = sign_entry("test-entry-1", &prev_hash, 1_000_000, &payload_digest, key);
        // Wrap in ed25519: prefix so LedgerVerifier can detect scheme.
        let mut e = entry;
        e.signature = format!("ed25519:{}", e.signature);
        e
    }

    fn make_hmac_entry(secret: &[u8; 32]) -> SignedLedgerEntry {
        let prev_hash = [0u8; 32];
        let payload_digest: [u8; 32] = sha2::Sha256::digest(b"hmac-payload").into();
        sign_entry_hmac(
            "hmac-entry-1",
            &prev_hash,
            2_000_000,
            &payload_digest,
            0,
            secret,
        )
    }

    #[test]
    fn test_dual_mode_verify_ed25519() {
        let key = gen_key();
        let entry = make_ed25519_entry(&key);
        let verifier = LedgerVerifier::new_ed25519(key.verifying_key());
        assert!(verifier.detect_and_verify(&entry).is_ok());
    }

    #[test]
    fn test_dual_mode_verify_hmac_legacy() {
        let secret = [0x42u8; 32];
        let entry = make_hmac_entry(&secret);
        let key = gen_key();
        let verifier = LedgerVerifier::new_dual(key.verifying_key(), secret);
        assert!(verifier.detect_and_verify(&entry).is_ok());
    }

    #[test]
    fn test_scheme_mismatch_rejected() {
        // Build an Ed25519 entry but try to verify with an HMAC-only verifier.
        let key = gen_key();
        let entry = make_ed25519_entry(&key);
        let verifier = LedgerVerifier::new_hmac_legacy([0xabu8; 32]);
        assert_eq!(
            verifier.detect_and_verify(&entry),
            Err(LedgerSigError::NoEd25519Key)
        );
    }
}
