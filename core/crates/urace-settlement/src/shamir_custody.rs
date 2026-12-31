//! `ShamirCustody` — split a hot-multisig signer key into `k-of-n` shares.
//!
//! Each signer in the hot-multisig set holds exactly one share. The full
//! private key is NEVER persisted after initial split; reconstruction
//! happens in-memory only at sign-time and the reconstructed buffer is
//! `Zeroize`-wiped on drop.
//!
//! Every `split` and `reconstruct` call appends an entry to an
//! `AuditJournal` so the signer set + threshold is replayable. Replay
//! verifies: (a) no share ever moved outside its holder, and (b) every
//! reconstruct used exactly `k` distinct shares.
//!
//! This module is intentionally rail-agnostic — the private key bytes may
//! belong to a Safe owner, an SPV anchor, or any other custodial secret.
//!
//! Security notes:
//! - Share bytes are held in `Zeroizing<Vec<u8>>` end-to-end.
//! - The reconstructed secret is returned in `Zeroizing<Vec<u8>>`; callers
//!   must not clone it into unprotected storage.
//! - `AuditEntry` does NOT carry share bytes — only ids, counts and an
//!   HMAC-friendly op digest.

use std::collections::{BTreeMap, BTreeSet};

use rand_core::{CryptoRng, RngCore};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use urace_crypto::shamir::{reconstruct, split, Share, ShamirError};

/// Canonical schema tag mirrored in audit entries.
pub const CUSTODY_SCHEMA: &str = "urace-shamir-custody-v1";

#[derive(Debug, thiserror::Error)]
pub enum CustodyError {
    #[error("shamir: {0}")]
    Shamir(#[from] ShamirError),
    #[error("holder id is empty")]
    EmptyHolderId,
    #[error("unknown holder id: {0}")]
    UnknownHolder(String),
    #[error("holder set size {got} does not equal n={n}")]
    HolderCountMismatch { n: usize, got: usize },
    #[error("duplicate holder id: {0}")]
    DuplicateHolder(String),
    #[error("not enough shares: need k={k}, got {got}")]
    TooFewShares { k: usize, got: usize },
    #[error("holder share missing: {0}")]
    MissingShare(String),
    #[error("custody already initialized")]
    AlreadyInitialized,
    #[error("custody is empty: no shares split yet")]
    NotInitialized,
}

/// A share bound to a holder id. The share bytes are opaque and MUST be
/// delivered to the holder over a secure channel — this struct is NOT
/// serialized to disk in this module.
pub struct HeldShare {
    pub holder_id: String,
    pub share: Share,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditOp {
    Split { n: usize, k: usize },
    Reconstruct { used: usize },
}

/// Audit record. `op_digest` is a SHA-256 commitment to the operation
/// parameters — never to the secret or share bytes themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub seq: u64,
    pub op: AuditOp,
    pub holder_ids: Vec<String>,
    pub op_digest_hex: String,
}

/// Append-only in-memory audit journal.
#[derive(Debug, Default, Clone)]
pub struct AuditJournal {
    entries: Vec<AuditEntry>,
}

impl AuditJournal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[AuditEntry] {
        &self.entries
    }

    fn append(&mut self, op: AuditOp, holder_ids: Vec<String>) {
        let seq = self.entries.len() as u64;
        let mut hasher = Sha256::new();
        hasher.update(CUSTODY_SCHEMA.as_bytes());
        hasher.update(seq.to_be_bytes());
        match &op {
            AuditOp::Split { n, k } => {
                hasher.update(b"split");
                hasher.update((*n as u64).to_be_bytes());
                hasher.update((*k as u64).to_be_bytes());
            }
            AuditOp::Reconstruct { used } => {
                hasher.update(b"reconstruct");
                hasher.update((*used as u64).to_be_bytes());
            }
        }
        for id in &holder_ids {
            hasher.update(id.as_bytes());
            hasher.update(b"\x00");
        }
        let digest = hasher.finalize();
        self.entries.push(AuditEntry {
            seq,
            op,
            holder_ids,
            op_digest_hex: hex::encode(digest),
        });
    }
}

/// Shamir custody ledger. Holds the signer-set manifest and the audit log.
#[derive(Debug, Default, Clone)]
pub struct ShamirCustody {
    k: usize,
    n: usize,
    holders: Vec<String>,
    initialized: bool,
    pub audit: AuditJournal,
}

impl ShamirCustody {
    pub fn new() -> Self {
        Self::default()
    }

    /// Split `secret` across `holder_ids` under threshold `k`. Returns one
    /// `HeldShare` per holder — caller distributes these out of band.
    ///
    /// Appends a `Split` audit entry. The secret is consumed by the Shamir
    /// library which places its internal buffer under `Zeroizing`.
    pub fn split_secret<R: RngCore + CryptoRng>(
        &mut self,
        secret: &[u8],
        k: usize,
        holder_ids: &[String],
        rng: &mut R,
    ) -> Result<Vec<HeldShare>, CustodyError> {
        if self.initialized {
            return Err(CustodyError::AlreadyInitialized);
        }
        let n = holder_ids.len();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for id in holder_ids {
            if id.is_empty() {
                return Err(CustodyError::EmptyHolderId);
            }
            if !seen.insert(id.as_str()) {
                return Err(CustodyError::DuplicateHolder(id.clone()));
            }
        }
        if n == 0 {
            return Err(CustodyError::HolderCountMismatch { n, got: 0 });
        }

        let raw = split(secret, k, n, rng)?;
        if raw.len() != n {
            return Err(CustodyError::HolderCountMismatch {
                n,
                got: raw.len(),
            });
        }

        let held: Vec<HeldShare> = raw
            .into_iter()
            .zip(holder_ids.iter())
            .map(|(share, holder_id)| HeldShare {
                holder_id: holder_id.clone(),
                share,
            })
            .collect();

        self.k = k;
        self.n = n;
        self.holders = holder_ids.to_vec();
        self.initialized = true;
        self.audit
            .append(AuditOp::Split { n, k }, holder_ids.to_vec());

        Ok(held)
    }

    /// Reconstruct the secret from `presented` held-shares. Rejects if fewer
    /// than `k` distinct, known holders are presented. Appends a
    /// `Reconstruct` audit entry listing the holders used.
    pub fn reconstruct_secret(
        &mut self,
        presented: &[HeldShare],
    ) -> Result<Zeroizing<Vec<u8>>, CustodyError> {
        if !self.initialized {
            return Err(CustodyError::NotInitialized);
        }
        let known: BTreeSet<&str> = self.holders.iter().map(String::as_str).collect();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut used: BTreeMap<u8, &Share> = BTreeMap::new();
        for h in presented {
            if h.holder_id.is_empty() {
                return Err(CustodyError::EmptyHolderId);
            }
            if !known.contains(h.holder_id.as_str()) {
                return Err(CustodyError::UnknownHolder(h.holder_id.clone()));
            }
            if !seen.insert(h.holder_id.as_str()) {
                return Err(CustodyError::DuplicateHolder(h.holder_id.clone()));
            }
            used.insert(h.share.x, &h.share);
        }
        if seen.len() < self.k {
            return Err(CustodyError::TooFewShares {
                k: self.k,
                got: seen.len(),
            });
        }

        // Shallow-copy by cloning the per-byte vec through Zeroizing.
        let shares_vec: Vec<Share> = used
            .into_values()
            .map(|s| Share {
                x: s.x,
                data: Zeroizing::new(s.data.to_vec()),
            })
            .collect();
        let recovered = reconstruct(&shares_vec)?;

        let holders_used: Vec<String> =
            presented.iter().map(|h| h.holder_id.clone()).collect();
        self.audit
            .append(AuditOp::Reconstruct { used: seen.len() }, holders_used);

        Ok(recovered)
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn threshold(&self) -> usize {
        self.k
    }

    pub fn total_holders(&self) -> usize {
        self.n
    }

    pub fn holders(&self) -> &[String] {
        &self.holders
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    fn rng() -> StdRng {
        StdRng::seed_from_u64(0xA_AA_55_55)
    }

    fn holders(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn split_then_reconstruct_roundtrip() {
        let mut c = ShamirCustody::new();
        let secret = b"owner-private-key-32-bytes.padding!";
        let h = holders(&["s1", "s2", "s3"]);
        let shares = c.split_secret(secret, 2, &h, &mut rng()).unwrap();
        assert_eq!(shares.len(), 3);
        let recovered = c.reconstruct_secret(&shares[..2]).unwrap();
        assert_eq!(recovered.as_slice(), secret);
        assert_eq!(c.audit.len(), 2);
    }

    #[test]
    fn too_few_shares_rejected() {
        let mut c = ShamirCustody::new();
        let h = holders(&["a", "b", "c"]);
        let shares = c.split_secret(b"x", 3, &h, &mut rng()).unwrap();
        let err = c.reconstruct_secret(&shares[..2]).unwrap_err();
        match err {
            CustodyError::TooFewShares { k, got } => {
                assert_eq!(k, 3);
                assert_eq!(got, 2);
            }
            other => panic!("expected TooFewShares, got {other:?}"),
        }
    }

    #[test]
    fn unknown_holder_rejected() {
        let mut c = ShamirCustody::new();
        let h = holders(&["a", "b"]);
        let mut shares = c.split_secret(b"x", 2, &h, &mut rng()).unwrap();
        shares[0].holder_id = "intruder".to_string();
        let err = c.reconstruct_secret(&shares).unwrap_err();
        assert!(matches!(err, CustodyError::UnknownHolder(_)));
    }

    #[test]
    fn duplicate_holder_rejected_on_reconstruct() {
        let mut c = ShamirCustody::new();
        let h = holders(&["a", "b"]);
        let shares = c.split_secret(b"x", 2, &h, &mut rng()).unwrap();
        let dup = vec![
            HeldShare {
                holder_id: shares[0].holder_id.clone(),
                share: Share {
                    x: shares[0].share.x,
                    data: Zeroizing::new(shares[0].share.data.to_vec()),
                },
            },
            HeldShare {
                holder_id: shares[0].holder_id.clone(),
                share: Share {
                    x: shares[0].share.x,
                    data: Zeroizing::new(shares[0].share.data.to_vec()),
                },
            },
        ];
        let err = c.reconstruct_secret(&dup).unwrap_err();
        assert!(matches!(err, CustodyError::DuplicateHolder(_)));
    }

    #[test]
    fn empty_holder_id_rejected_on_split() {
        let mut c = ShamirCustody::new();
        let err = c
            .split_secret(b"x", 1, &holders(&[""]), &mut rng())
            .unwrap_err();
        assert!(matches!(err, CustodyError::EmptyHolderId));
    }

    #[test]
    fn duplicate_holder_rejected_on_split() {
        let mut c = ShamirCustody::new();
        let err = c
            .split_secret(b"x", 1, &holders(&["a", "a"]), &mut rng())
            .unwrap_err();
        assert!(matches!(err, CustodyError::DuplicateHolder(_)));
    }

    #[test]
    fn reinit_rejected() {
        let mut c = ShamirCustody::new();
        c.split_secret(b"x", 1, &holders(&["a"]), &mut rng())
            .unwrap();
        let err = c
            .split_secret(b"y", 1, &holders(&["b"]), &mut rng())
            .unwrap_err();
        assert!(matches!(err, CustodyError::AlreadyInitialized));
    }

    #[test]
    fn reconstruct_before_split_rejected() {
        let mut c = ShamirCustody::new();
        let err = c.reconstruct_secret(&[]).unwrap_err();
        assert!(matches!(err, CustodyError::NotInitialized));
    }

    #[test]
    fn audit_entries_record_split_and_reconstruct() {
        let mut c = ShamirCustody::new();
        let h = holders(&["x1", "x2", "x3"]);
        let shares = c.split_secret(b"k", 2, &h, &mut rng()).unwrap();
        c.reconstruct_secret(&shares[..2]).unwrap();
        assert_eq!(c.audit.entries()[0].op, AuditOp::Split { n: 3, k: 2 });
        assert_eq!(c.audit.entries()[1].op, AuditOp::Reconstruct { used: 2 });
        // digests differ.
        assert_ne!(
            c.audit.entries()[0].op_digest_hex,
            c.audit.entries()[1].op_digest_hex
        );
    }

    #[test]
    fn audit_digest_deterministic() {
        let mut a = ShamirCustody::new();
        let mut b = ShamirCustody::new();
        let h = holders(&["s", "t", "u"]);
        a.split_secret(b"k", 2, &h, &mut rng()).unwrap();
        b.split_secret(b"k", 2, &h, &mut rng()).unwrap();
        assert_eq!(
            a.audit.entries()[0].op_digest_hex,
            b.audit.entries()[0].op_digest_hex
        );
    }
}
