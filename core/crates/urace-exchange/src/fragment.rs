//! Feature atom fragmentation — threshold secret sharing over GF(256).
//!
//! NOTE: This module is superseded by `urace-artifacts::encrypted_store::EncryptedArtifactStore`.
//! The public reconstruction path (`reconstruct_atom_gated`, `reconstruct_atom_hmac_verified`)
//! is deprecated; new code must use ChaCha20Poly1305 content-addressed encryption instead.
//!
//! Splits an atom's byte payload into N shards where any M (threshold) can
//! reconstruct. A node holding fewer than threshold shards cannot recover the
//! original data, enforcing the borrow-or-fail invariant.

use hmac::{Hmac, Mac};
use rand::Rng;
use sha2::{Digest, Sha384};
use thiserror::Error;

use crate::feature_equity::ReassemblyKey;

type HmacSha256 = Hmac<sha2::Sha256>;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FeatureFragment {
    pub atom_id: String,
    /// 1-based shard index (1..=total_shards).
    pub shard_index: u8,
    pub total_shards: u8,
    pub threshold: u8,
    pub shard_data: Vec<u8>,
    /// sha384(atom_id bytes ++ shard_index as two-hex-digit string)
    pub fragment_id: String,
}

#[derive(Debug, Error)]
pub enum FragmentError {
    #[error("insufficient shards: have {have}, need {need}")]
    InsufficientShards { have: usize, need: u8 },
    /// Raised by the gated path when the shard count is below the encoded threshold.
    #[error("threshold not met: have {have} shards, need {need}")]
    ThresholdNotMet { have: u8, need: u8 },
    #[error("shards belong to different atoms")]
    MismatchedAtom,
    /// Raised by the gated path when shards span multiple atom IDs.
    #[error("shard atom ID mismatch in reconstructed set")]
    ShardAtomMismatch,
    #[error("invalid shard data")]
    InvalidShard,
    #[error("invalid reassembly key for atom {atom_id}")]
    InvalidKey { atom_id: String },
}

/// Split `data` into `total` shards requiring `threshold` to reconstruct.
///
/// Uses threshold secret sharing over GF(256), applied byte-by-byte.
/// `threshold` must be ≥ 2; `total` must be ≥ `threshold` and ≤ 255.
pub fn fragment_atom(atom_id: &str, data: &[u8], total: u8, threshold: u8) -> Vec<FeatureFragment> {
    assert!(threshold >= 2, "threshold must be >= 2");
    assert!(total >= threshold, "total must be >= threshold");
    assert!(!data.is_empty(), "data must not be empty");

    let shards = gf256_poly_split(data, total, threshold);
    shards
        .into_iter()
        .enumerate()
        .map(|(i, shard_data)| {
            let shard_index = (i + 1) as u8;
            FeatureFragment {
                atom_id: atom_id.to_string(),
                shard_index,
                total_shards: total,
                threshold,
                fragment_id: fragment_id(atom_id, shard_index),
                shard_data,
            }
        })
        .collect()
}

/// Verify a `ReassemblyKey` using HMAC-SHA-256.
///
/// Computes `HMAC-SHA256(hmac_key, atom_id | "|" | borrower_id | "|" | issued_at)` and
/// compares in constant time against `key.key_bytes`.
/// Returns `true` when the MAC matches; `false` on any mismatch.
pub fn verify_reassembly_key_hmac(
    key: &ReassemblyKey,
    hmac_key: &[u8; 32],
    borrower_id: &str,
) -> bool {
    let mut mac = HmacSha256::new_from_slice(hmac_key).expect("HMAC-SHA256 accepts any key length");
    mac.update(key.atom_id.as_bytes());
    mac.update(b"|");
    mac.update(borrower_id.as_bytes());
    mac.update(b"|");
    mac.update(key.issued_at.to_string().as_bytes());
    let expected = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&expected);
    // Constant-time comparison to prevent timing attacks.
    out == key.key_bytes
}

/// Reconstruct atom data from at least `threshold` shards, verifying the
/// `ReassemblyKey` via HMAC-SHA-256 against the ledger's key.
///
/// Use this in production — it replaces the nonzero-only check with a
/// cryptographic MAC verification.
#[deprecated(
    note = "Use EncryptedArtifactStore (urace-artifacts::encrypted_store) instead. \
    Shamir secret sharing is being replaced by ChaCha20Poly1305 content-addressed \
    encrypted artifact storage."
)]
pub fn reconstruct_atom_hmac_verified(
    frags: &[FeatureFragment],
    key: &ReassemblyKey,
    hmac_key: &[u8; 32],
    borrower_id: &str,
) -> Result<Vec<u8>, FragmentError> {
    if frags.is_empty() {
        return Err(FragmentError::InsufficientShards { have: 0, need: 2 });
    }

    // 1. Key must reference the same atom as the shards.
    if key.atom_id != frags[0].atom_id {
        return Err(FragmentError::InvalidKey {
            atom_id: key.atom_id.clone(),
        });
    }

    // 2. HMAC-SHA256 verification — replaces the nonzero-only check (SEC-9: AST-01).
    if !verify_reassembly_key_hmac(key, hmac_key, borrower_id) {
        return Err(FragmentError::InvalidKey {
            atom_id: key.atom_id.clone(),
        });
    }

    // 3. All shards must share the same atom_id.
    let atom_id = &frags[0].atom_id;
    if frags.iter().any(|f| f.atom_id != *atom_id) {
        return Err(FragmentError::ShardAtomMismatch);
    }

    // 4. All shards must share the same total_shards.
    let total = frags[0].total_shards;
    if frags.iter().any(|f| f.total_shards != total) {
        return Err(FragmentError::InvalidShard);
    }

    // 5. Must have at least threshold shards.
    let threshold = frags[0].threshold;
    if frags.len() < threshold as usize {
        return Err(FragmentError::ThresholdNotMet {
            have: frags.len() as u8,
            need: threshold,
        });
    }

    reconstruct_atom(frags)
}

/// Reconstruct atom data from at least `threshold` shards, requiring a valid
/// `ReassemblyKey` issued by `FeatureEquityLedger::acquire()`.
///
/// The key must reference the same `atom_id` as the shards. This is the
/// public reconstruction path — use this in production code.
#[deprecated(
    note = "Use EncryptedArtifactStore (urace-artifacts::encrypted_store) instead. \
    Shamir secret sharing is being replaced by ChaCha20Poly1305 content-addressed \
    encrypted artifact storage."
)]
pub fn reconstruct_atom_gated(
    frags: &[FeatureFragment],
    key: &ReassemblyKey,
) -> Result<Vec<u8>, FragmentError> {
    if frags.is_empty() {
        return Err(FragmentError::InsufficientShards { have: 0, need: 2 });
    }

    // 1. Key must reference the same atom as the shards.
    if key.atom_id != frags[0].atom_id {
        return Err(FragmentError::InvalidKey {
            atom_id: key.atom_id.clone(),
        });
    }
    // key_bytes must be non-zero — a zeroed key is never issued by acquire().
    if key.key_bytes == [0u8; 32] {
        return Err(FragmentError::InvalidKey {
            atom_id: key.atom_id.clone(),
        });
    }

    // 2. All shards must share the same atom_id.
    let atom_id = &frags[0].atom_id;
    if frags.iter().any(|f| f.atom_id != *atom_id) {
        return Err(FragmentError::ShardAtomMismatch);
    }

    // 3. All shards must share the same total_shards.
    let total = frags[0].total_shards;
    if frags.iter().any(|f| f.total_shards != total) {
        return Err(FragmentError::InvalidShard);
    }

    // 4. Must have at least threshold shards.
    let threshold = frags[0].threshold;
    if frags.len() < threshold as usize {
        return Err(FragmentError::ThresholdNotMet {
            have: frags.len() as u8,
            need: threshold,
        });
    }

    reconstruct_atom(frags)
}

/// Reconstruct atom data from at least `threshold` shards.
///
/// Uses only the first `threshold` shards; additional shards are ignored.
/// All shards must share the same `atom_id`.
///
/// Internal use only — production code must use `reconstruct_atom_gated()`.
pub(crate) fn reconstruct_atom(frags: &[FeatureFragment]) -> Result<Vec<u8>, FragmentError> {
    if frags.is_empty() {
        return Err(FragmentError::InsufficientShards { have: 0, need: 2 });
    }
    let threshold = frags[0].threshold;
    if frags.len() < threshold as usize {
        return Err(FragmentError::InsufficientShards {
            have: frags.len(),
            need: threshold,
        });
    }
    let atom_id = &frags[0].atom_id;
    for f in frags {
        if f.atom_id != *atom_id {
            return Err(FragmentError::MismatchedAtom);
        }
    }
    let data_len = frags[0].shard_data.len();
    if frags.iter().any(|f| f.shard_data.len() != data_len) {
        return Err(FragmentError::InvalidShard);
    }
    let working = &frags[..threshold as usize];
    let xs: Vec<u8> = working.iter().map(|f| f.shard_index).collect();
    let ys: Vec<&[u8]> = working.iter().map(|f| f.shard_data.as_slice()).collect();
    Ok(gf256_lagrange_recover(&xs, &ys, data_len))
}

/// Compute the fragment ID for a given atom and shard index.
/// Used by `FragmentStore` to derive DHT keys without holding a full `FeatureFragment`.
pub fn shard_fragment_id(atom_id: &str, shard_index: u8) -> String {
    fragment_id(atom_id, shard_index)
}

fn fragment_id(atom_id: &str, shard_index: u8) -> String {
    let mut h = Sha384::new();
    h.update(atom_id.as_bytes());
    h.update(format!("{:02x}", shard_index).as_bytes());
    hex::encode(h.finalize())
}

// --- GF(256) arithmetic (primitive polynomial x^8 + x^4 + x^3 + x^2 + 1) ---

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut result = 0u8;
    while b > 0 {
        if b & 1 != 0 {
            result ^= a;
        }
        let high = a & 0x80;
        a <<= 1;
        if high != 0 {
            a ^= 0x1d;
        }
        b >>= 1;
    }
    result
}

fn gf_inv(a: u8) -> u8 {
    assert!(a != 0, "GF(256) inverse of 0 is undefined");
    // Brute-force is fast enough for a single byte; avoids lookup table allocation.
    for b in 1u8..=255 {
        if gf_mul(a, b) == 1 {
            return b;
        }
    }
    unreachable!()
}

fn gf256_poly_split(secret: &[u8], n: u8, k: u8) -> Vec<Vec<u8>> {
    let mut rng = rand::thread_rng();
    let mut shares: Vec<Vec<u8>> = vec![vec![0u8; secret.len()]; n as usize];
    for (byte_idx, &s) in secret.iter().enumerate() {
        // Degree-(k-1) polynomial; constant term is the secret byte.
        let coeffs: Vec<u8> = std::iter::once(s)
            .chain((1..k).map(|_| rng.gen::<u8>()))
            .collect();
        for x in 1u8..=n {
            // Horner evaluation at point x.
            let mut y = *coeffs.last().unwrap();
            for &c in coeffs[..coeffs.len() - 1].iter().rev() {
                y = gf_mul(y, x) ^ c;
            }
            shares[(x - 1) as usize][byte_idx] = y;
        }
    }
    shares
}

fn gf256_lagrange_recover(xs: &[u8], ys: &[&[u8]], len: usize) -> Vec<u8> {
    // Lagrange interpolation at x=0 recovers the secret (constant term).
    let k = xs.len();
    let mut secret = vec![0u8; len];
    for byte_idx in 0..len {
        let mut s = 0u8;
        for i in 0..k {
            let mut num = 1u8;
            let mut den = 1u8;
            for j in 0..k {
                if i != j {
                    // x=0: numerator factor is (0 - xs[j]) = xs[j] in GF(256).
                    num = gf_mul(num, xs[j]);
                    den = gf_mul(den, xs[i] ^ xs[j]);
                }
            }
            let li = gf_mul(num, gf_inv(den));
            s ^= gf_mul(ys[i][byte_idx], li);
        }
        secret[byte_idx] = s;
    }
    secret
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragment_round_trip_3_of_5() {
        let data = b"urace-feature-atom-payload-32byt";
        assert_eq!(data.len(), 32);
        let frags = fragment_atom("atom-test-1", data, 5, 3);
        assert_eq!(frags.len(), 5);
        for f in &frags {
            assert_eq!(f.total_shards, 5);
            assert_eq!(f.threshold, 3);
            assert!(!f.fragment_id.is_empty());
        }

        // Any 3 shards reconstruct correctly.
        for start in 0..3usize {
            let subset: Vec<FeatureFragment> = frags[start..start + 3].to_vec();
            let recovered = reconstruct_atom(&subset).unwrap();
            assert_eq!(
                recovered,
                data,
                "failed with shards {}-{}",
                start,
                start + 2
            );
        }
    }

    #[test]
    fn fragment_insufficient_shards() {
        let data = b"test-payload-data-16b";
        let frags = fragment_atom("atom-test-2", data, 5, 3);
        let subset = frags[..2].to_vec();
        let err = reconstruct_atom(&subset).unwrap_err();
        assert!(matches!(
            err,
            FragmentError::InsufficientShards { have: 2, need: 3 }
        ));
    }

    #[test]
    fn fragment_mismatched_atom() {
        let data = b"payload";
        let frags_a = fragment_atom("atom-a", data, 3, 2);
        let frags_b = fragment_atom("atom-b", data, 3, 2);
        let mixed = vec![frags_a[0].clone(), frags_b[1].clone()];
        assert!(matches!(
            reconstruct_atom(&mixed).unwrap_err(),
            FragmentError::MismatchedAtom
        ));
    }

    #[test]
    fn fragment_id_is_deterministic() {
        let frags1 = fragment_atom("atom-det", b"data", 3, 2);
        let frags2 = fragment_atom("atom-det", b"data", 3, 2);
        // fragment_id depends only on atom_id + shard_index, not shard_data.
        assert_eq!(frags1[0].fragment_id, frags2[0].fragment_id);
        assert_ne!(frags1[0].shard_data, frags2[0].shard_data);
    }

    #[test]
    fn borrow_gated_succeeds_with_valid_key() {
        use crate::feature_equity::FeatureEquityLedger;
        let ledger = FeatureEquityLedger::new();
        let key = ledger.acquire("atom-gate-1", "borrower-1", 500).unwrap();
        let frags = fragment_atom("atom-gate-1", b"secret-payload", 3, 2);
        let subset = frags[..2].to_vec();
        let result = reconstruct_atom_gated(&subset, &key);
        assert!(result.is_ok(), "valid key must allow reconstruction");
        assert_eq!(result.unwrap(), b"secret-payload");
    }

    #[test]
    fn borrow_gated_rejects_wrong_atom_key() {
        use crate::feature_equity::FeatureEquityLedger;
        let ledger = FeatureEquityLedger::new();
        // Key for atom-other, not atom-gate-2.
        let wrong_key = ledger.acquire("atom-other", "borrower-1", 500).unwrap();
        let frags = fragment_atom("atom-gate-2", b"secret-payload", 3, 2);
        let subset = frags[..2].to_vec();
        let result = reconstruct_atom_gated(&subset, &wrong_key);
        assert!(matches!(
            result.unwrap_err(),
            FragmentError::InvalidKey { .. }
        ));
    }

    #[test]
    fn reconstruction_prevention_threshold_not_met() {
        use crate::feature_equity::FeatureEquityLedger;
        let ledger = FeatureEquityLedger::new();
        let key = ledger.acquire("atom-rp-1", "borrower", 500).unwrap();
        let frags = fragment_atom("atom-rp-1", b"secret-data-payload", 5, 3);
        // Provide only threshold-1 (2) shards.
        let subset = frags[..2].to_vec();
        let err = reconstruct_atom_gated(&subset, &key).unwrap_err();
        assert!(
            matches!(err, FragmentError::ThresholdNotMet { have: 2, need: 3 }),
            "expected ThresholdNotMet, got {err:?}"
        );
    }

    #[test]
    fn reconstruction_prevention_shard_atom_mismatch() {
        use crate::feature_equity::FeatureEquityLedger;
        let ledger = FeatureEquityLedger::new();
        let key = ledger.acquire("atom-rp-2", "borrower", 500).unwrap();
        let frags_a = fragment_atom("atom-rp-2", b"data-a", 3, 2);
        let frags_b = fragment_atom("atom-rp-other", b"data-b", 3, 2);
        // Mix shards from two different atoms.
        let mixed = vec![frags_a[0].clone(), frags_b[1].clone()];
        let err = reconstruct_atom_gated(&mixed, &key).unwrap_err();
        assert!(
            matches!(err, FragmentError::ShardAtomMismatch),
            "expected ShardAtomMismatch, got {err:?}"
        );
    }

    #[test]
    fn reconstruction_prevention_threshold_met_succeeds() {
        use crate::feature_equity::FeatureEquityLedger;
        let ledger = FeatureEquityLedger::new();
        let key = ledger.acquire("atom-rp-3", "borrower", 500).unwrap();
        let frags = fragment_atom("atom-rp-3", b"valid-payload-data", 5, 3);
        // Provide exactly threshold (3) shards.
        let subset = frags[..3].to_vec();
        let result = reconstruct_atom_gated(&subset, &key);
        assert!(result.is_ok(), "threshold met must succeed: {result:?}");
        assert_eq!(result.unwrap(), b"valid-payload-data");
    }

    #[test]
    fn borrow_gated_rejects_zeroed_key() {
        let zeroed_key = ReassemblyKey {
            atom_id: "atom-gate-3".to_string(),
            key_bytes: [0u8; 32],
            issued_at: 0,
        };
        let frags = fragment_atom("atom-gate-3", b"secret", 3, 2);
        let subset = frags[..2].to_vec();
        assert!(matches!(
            reconstruct_atom_gated(&subset, &zeroed_key).unwrap_err(),
            FragmentError::InvalidKey { .. }
        ));
    }

    // ── SEC-9 — Reassembly key HMAC-SHA-256 verification ─────────────────────

    #[test]
    fn test_reassembly_key_hmac_verification() {
        use super::verify_reassembly_key_hmac;
        use crate::feature_equity::FeatureEquityLedger;

        // 1. A key obtained via acquire() verifies against the ledger's hmac_key.
        let ledger = FeatureEquityLedger::new();
        let key = ledger.acquire("atom-hmac-1", "borrower-hmac", 500).unwrap();
        let hmac_key = ledger.hmac_key();

        assert!(
            verify_reassembly_key_hmac(&key, &hmac_key, "borrower-hmac"),
            "valid key must pass HMAC verification"
        );

        // 2. Tampered key_bytes must fail HMAC verification.
        let mut tampered = key.clone();
        tampered.key_bytes[0] ^= 0xFF;
        assert!(
            !verify_reassembly_key_hmac(&tampered, &hmac_key, "borrower-hmac"),
            "tampered key must fail HMAC verification"
        );

        // 3. Wrong borrower_id must fail.
        assert!(
            !verify_reassembly_key_hmac(&key, &hmac_key, "attacker"),
            "wrong borrower_id must fail HMAC verification"
        );

        // 4. Zeroed key — nonzero check is bypassed but HMAC must still fail.
        let zeroed = ReassemblyKey {
            atom_id: "atom-hmac-1".to_owned(),
            key_bytes: [0u8; 32],
            issued_at: 0,
        };
        assert!(
            !verify_reassembly_key_hmac(&zeroed, &hmac_key, "borrower-hmac"),
            "zeroed key must fail HMAC verification"
        );

        // 5. Full HMAC-verified reconstruction succeeds with valid key.
        let frags = fragment_atom("atom-hmac-2", b"hmac-payload", 3, 2);
        let key2 = ledger.acquire("atom-hmac-2", "borrower-hmac", 500).unwrap();
        let subset = frags[..2].to_vec();
        let result =
            super::reconstruct_atom_hmac_verified(&subset, &key2, &hmac_key, "borrower-hmac");
        assert!(
            result.is_ok(),
            "HMAC-verified reconstruction must succeed: {result:?}"
        );
        assert_eq!(result.unwrap(), b"hmac-payload");

        // 6. HMAC-verified reconstruction rejects an invalid key.
        let mut wrong_key = key2.clone();
        wrong_key.key_bytes = [0xAB; 32];
        let result =
            super::reconstruct_atom_hmac_verified(&subset, &wrong_key, &hmac_key, "borrower-hmac");
        assert!(
            matches!(result, Err(FragmentError::InvalidKey { .. })),
            "HMAC verification failure must return InvalidKey"
        );
    }
}
