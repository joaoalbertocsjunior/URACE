//! HMAC-chained ledger of loaded context layers.
//!
//! Every time the loader admits a context document into the runtime it
//! appends a [`RevisionEntry`] to the ledger. Each entry's HMAC is chained
//! into the next via
//!
//! ```text
//! mac_i = HMAC_SHA256(key, mac_{i-1} || canonical(entry_i))
//! ```
//!
//! so that offline auditors can prove the full history is byte-identical
//! and that no entry has been reordered, replaced, or dropped. The ledger
//! enforces monotone `(scope, revision, epoch)` tuples and rejects
//! regressions (design §J).

use crate::canonical::digest_of_canonical;
use crate::types::{ContextScope, Digest32, SignerId};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use thiserror::Error;

type HmacSha256 = Hmac<Sha256>;

/// HMAC-SHA256 chain anchor written at ledger birth so empty ledgers are
/// still distinguishable from one another. Length-prefixed, versioned.
pub const CONTEXT_REVISION_DOMAIN: &[u8] = b"urace.context.rev.v1";

/// One admitted document's audit tuple.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct RevisionEntry {
    pub scope: ContextScope,
    pub revision: u64,
    pub epoch: u64,
    pub digest: Digest32,
    pub canonical_len: u32,
    pub signer: Option<SignerId>,
    /// MAC of the preceding entry (zeros for the first entry after the
    /// anchor) — included so each entry is self-descriptive even if read
    /// out of order.
    pub prev_mac: [u8; 32],
    /// MAC produced by this entry.
    pub mac: [u8; 32],
}

/// Fail-closed error set.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ContextRevisionError {
    #[error("revision regression for scope {scope:?}: prev={prev}, incoming={incoming}")]
    RevisionRegression {
        scope: ContextScope,
        prev: u64,
        incoming: u64,
    },
    #[error("epoch regression for scope {scope:?}: prev={prev}, incoming={incoming}")]
    EpochRegression {
        scope: ContextScope,
        prev: u64,
        incoming: u64,
    },
    #[error("duplicate digest for scope {scope:?}")]
    DuplicateDigest { scope: ContextScope },
    #[error("ledger chain mismatch at index {index}")]
    ChainMismatch { index: usize },
    #[error("ledger hmac key must be non-zero and 32 bytes")]
    InvalidKey,
}

/// Append-only, HMAC-chained ledger. Not thread-safe — callers are expected
/// to serialize access (one-writer discipline) upstream.
#[derive(Debug, Clone)]
pub struct ContextRevisionLedger {
    hmac_key: [u8; 32],
    entries: Vec<RevisionEntry>,
    anchor: [u8; 32],
}

impl ContextRevisionLedger {
    /// Create a new empty ledger. The key must be non-zero (we reject the
    /// all-zero key to catch uninitialized state).
    pub fn new(hmac_key: [u8; 32]) -> Result<Self, ContextRevisionError> {
        if hmac_key.iter().all(|b| *b == 0) {
            return Err(ContextRevisionError::InvalidKey);
        }
        let anchor = compute_anchor(&hmac_key);
        Ok(Self {
            hmac_key,
            entries: Vec::new(),
            anchor,
        })
    }

    /// Current tip MAC. Equal to the anchor if the ledger is empty.
    pub fn tip(&self) -> [u8; 32] {
        self.entries.last().map(|e| e.mac).unwrap_or(self.anchor)
    }

    /// Append a new revision for `scope`. Returns the new tip MAC.
    pub fn append(
        &mut self,
        scope: ContextScope,
        revision: u64,
        epoch: u64,
        digest: Digest32,
        canonical_len: u32,
        signer: Option<SignerId>,
    ) -> Result<[u8; 32], ContextRevisionError> {
        if let Some(prev) = self.latest_for(scope) {
            if revision <= prev.revision {
                return Err(ContextRevisionError::RevisionRegression {
                    scope,
                    prev: prev.revision,
                    incoming: revision,
                });
            }
            if epoch < prev.epoch {
                return Err(ContextRevisionError::EpochRegression {
                    scope,
                    prev: prev.epoch,
                    incoming: epoch,
                });
            }
            if prev.digest == digest {
                return Err(ContextRevisionError::DuplicateDigest { scope });
            }
        }

        let prev_mac = self.tip();
        let mac = chain_mac(
            &self.hmac_key,
            &prev_mac,
            scope,
            revision,
            epoch,
            &digest,
            canonical_len,
            signer.as_ref(),
        );

        self.entries.push(RevisionEntry {
            scope,
            revision,
            epoch,
            digest,
            canonical_len,
            signer,
            prev_mac,
            mac,
        });
        Ok(mac)
    }

    pub fn entries(&self) -> &[RevisionEntry] {
        &self.entries
    }

    /// Verify that `entries` form a valid chain under `hmac_key` starting
    /// from the fresh anchor computed from the same key. Used for offline
    /// audit / replay.
    pub fn verify(
        hmac_key: &[u8; 32],
        entries: &[RevisionEntry],
    ) -> Result<(), ContextRevisionError> {
        if hmac_key.iter().all(|b| *b == 0) {
            return Err(ContextRevisionError::InvalidKey);
        }
        let mut cursor = compute_anchor(hmac_key);
        for (i, e) in entries.iter().enumerate() {
            if e.prev_mac != cursor {
                return Err(ContextRevisionError::ChainMismatch { index: i });
            }
            let expected = chain_mac(
                hmac_key,
                &cursor,
                e.scope,
                e.revision,
                e.epoch,
                &e.digest,
                e.canonical_len,
                e.signer.as_ref(),
            );
            if expected != e.mac {
                return Err(ContextRevisionError::ChainMismatch { index: i });
            }
            cursor = e.mac;
        }
        Ok(())
    }

    fn latest_for(&self, scope: ContextScope) -> Option<&RevisionEntry> {
        self.entries.iter().rev().find(|e| e.scope == scope)
    }
}

fn compute_anchor(hmac_key: &[u8; 32]) -> [u8; 32] {
    let mut m = HmacSha256::new_from_slice(hmac_key).expect("hmac key is 32 bytes");
    m.update(CONTEXT_REVISION_DOMAIN);
    let tag = m.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&tag);
    out
}

#[allow(clippy::too_many_arguments)]
fn chain_mac(
    hmac_key: &[u8; 32],
    prev: &[u8; 32],
    scope: ContextScope,
    revision: u64,
    epoch: u64,
    digest: &Digest32,
    canonical_len: u32,
    signer: Option<&SignerId>,
) -> [u8; 32] {
    // Serialize the entry fields deterministically into a scratch buffer,
    // then run HMAC over (prev_mac || buf || digest_of_canonical(buf)). The
    // extra inner digest binds the content so a prefix extension cannot
    // forge a valid chain.
    let mut buf = Vec::with_capacity(96);
    buf.push(scope.rank());
    buf.extend_from_slice(&revision.to_le_bytes());
    buf.extend_from_slice(&epoch.to_le_bytes());
    buf.extend_from_slice(&digest.0);
    buf.extend_from_slice(&canonical_len.to_le_bytes());
    match signer {
        Some(s) => {
            buf.push(1);
            buf.extend_from_slice(&s.0);
        }
        None => {
            buf.push(0);
        }
    }

    let inner = digest_of_canonical(&buf);

    let mut m = HmacSha256::new_from_slice(hmac_key).expect("hmac key is 32 bytes");
    m.update(prev);
    m.update(&buf);
    m.update(&inner.0);
    let tag = m.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&tag);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> [u8; 32] {
        [7u8; 32]
    }

    fn digest(n: u8) -> Digest32 {
        Digest32([n; 32])
    }

    #[test]
    fn new_rejects_zero_key() {
        let err = ContextRevisionLedger::new([0u8; 32]).unwrap_err();
        assert_eq!(err, ContextRevisionError::InvalidKey);
    }

    #[test]
    fn empty_tip_equals_anchor() {
        let l = ContextRevisionLedger::new(key()).unwrap();
        assert_eq!(l.tip(), compute_anchor(&key()));
    }

    #[test]
    fn append_advances_tip() {
        let mut l = ContextRevisionLedger::new(key()).unwrap();
        let anchor = l.tip();
        let new_tip = l
            .append(ContextScope::Node, 1, 1, digest(1), 100, None)
            .unwrap();
        assert_ne!(new_tip, anchor);
        assert_eq!(new_tip, l.tip());
    }

    #[test]
    fn revision_regression_rejected() {
        let mut l = ContextRevisionLedger::new(key()).unwrap();
        l.append(ContextScope::Node, 2, 1, digest(1), 100, None)
            .unwrap();
        let err = l
            .append(ContextScope::Node, 2, 1, digest(2), 100, None)
            .unwrap_err();
        assert!(matches!(
            err,
            ContextRevisionError::RevisionRegression { .. }
        ));
    }

    #[test]
    fn epoch_regression_rejected() {
        let mut l = ContextRevisionLedger::new(key()).unwrap();
        l.append(ContextScope::Node, 1, 5, digest(1), 100, None)
            .unwrap();
        let err = l
            .append(ContextScope::Node, 2, 4, digest(2), 100, None)
            .unwrap_err();
        assert!(matches!(err, ContextRevisionError::EpochRegression { .. }));
    }

    #[test]
    fn duplicate_digest_rejected() {
        let mut l = ContextRevisionLedger::new(key()).unwrap();
        l.append(ContextScope::Node, 1, 1, digest(1), 100, None)
            .unwrap();
        let err = l
            .append(ContextScope::Node, 2, 2, digest(1), 100, None)
            .unwrap_err();
        assert!(matches!(err, ContextRevisionError::DuplicateDigest { .. }));
    }

    #[test]
    fn different_scopes_are_independent() {
        let mut l = ContextRevisionLedger::new(key()).unwrap();
        l.append(ContextScope::Node, 5, 5, digest(1), 100, None)
            .unwrap();
        // Product scope starts fresh — rev 1 is fine.
        l.append(ContextScope::Product, 1, 1, digest(2), 100, None)
            .unwrap();
    }

    #[test]
    fn verify_on_fresh_chain_succeeds() {
        let mut l = ContextRevisionLedger::new(key()).unwrap();
        l.append(ContextScope::Node, 1, 1, digest(1), 100, None)
            .unwrap();
        l.append(ContextScope::Product, 1, 1, digest(2), 100, None)
            .unwrap();
        l.append(ContextScope::Module, 1, 1, digest(3), 100, None)
            .unwrap();
        ContextRevisionLedger::verify(&key(), l.entries()).unwrap();
    }

    #[test]
    fn verify_detects_tamper() {
        let mut l = ContextRevisionLedger::new(key()).unwrap();
        l.append(ContextScope::Node, 1, 1, digest(1), 100, None)
            .unwrap();
        l.append(ContextScope::Product, 1, 1, digest(2), 100, None)
            .unwrap();
        let mut tampered: Vec<RevisionEntry> = l.entries().to_vec();
        tampered[1].digest = digest(9);
        let err = ContextRevisionLedger::verify(&key(), &tampered).unwrap_err();
        assert!(matches!(
            err,
            ContextRevisionError::ChainMismatch { index: 1 }
        ));
    }

    #[test]
    fn verify_detects_reorder() {
        let mut l = ContextRevisionLedger::new(key()).unwrap();
        l.append(ContextScope::Node, 1, 1, digest(1), 100, None)
            .unwrap();
        l.append(ContextScope::Product, 1, 1, digest(2), 100, None)
            .unwrap();
        let mut reordered: Vec<RevisionEntry> = l.entries().to_vec();
        reordered.swap(0, 1);
        let err = ContextRevisionLedger::verify(&key(), &reordered).unwrap_err();
        assert!(matches!(err, ContextRevisionError::ChainMismatch { .. }));
    }

    #[test]
    fn verify_rejects_zero_key() {
        let err = ContextRevisionLedger::verify(&[0u8; 32], &[]).unwrap_err();
        assert_eq!(err, ContextRevisionError::InvalidKey);
    }

    #[test]
    fn signer_change_changes_mac() {
        let mut l1 = ContextRevisionLedger::new(key()).unwrap();
        let mut l2 = ContextRevisionLedger::new(key()).unwrap();
        l1.append(ContextScope::Node, 1, 1, digest(1), 100, None)
            .unwrap();
        l2.append(
            ContextScope::Node,
            1,
            1,
            digest(1),
            100,
            Some(SignerId([3u8; 32])),
        )
        .unwrap();
        assert_ne!(l1.tip(), l2.tip());
    }

    #[test]
    fn deterministic_across_instances() {
        let mut a = ContextRevisionLedger::new(key()).unwrap();
        let mut b = ContextRevisionLedger::new(key()).unwrap();
        a.append(ContextScope::Node, 1, 1, digest(1), 100, None)
            .unwrap();
        b.append(ContextScope::Node, 1, 1, digest(1), 100, None)
            .unwrap();
        assert_eq!(a.tip(), b.tip());
    }
}
