//! Phase 0d.9 — Append-only, HMAC-chained Intent ledger with replay dedup.
//!
//! Every freeform prompt that clears intake lands here *before* dispatch. The
//! ledger provides three protocol-level guarantees:
//!
//! 1. **Dedup** — a `(nonce, epoch)` pair cannot be admitted twice within the
//!    sliding dedup window (≥ 2 epochs per CLAUDE.md edge-defense rule).
//! 2. **Chain hash** — `H_n = HMAC(key, H_{n-1} || seq_n || payload_hash_n)`
//!    (mirrors `urace-ledger`'s audit-chain invariant). The chain head is
//!    retrievable so an auditor can replay byte-identically from genesis.
//! 3. **Fail-closed** — stale epoch, future epoch, duplicate nonce, invalid
//!    `GoalSpec`, and chain rewind all return typed errors; the ledger never
//!    silently drops or coerces an admission.
//!
//! The ledger is deterministic: canonical bytes come from `serde_json` whose
//! `Map` is `BTreeMap`-backed when the `preserve_order` feature is off (which
//! the workspace enforces). No wall-clock reads, no RNG, no floats.

use crate::goal_spec::{validate, GoalSpec, GoalSpecError};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::BTreeMap;

type HmacSha256 = Hmac<Sha256>;

/// Default dedup horizon in epochs — mirrors the `≥ 2` floor in the edge-defense invariant.
pub const DEFAULT_DEDUP_WINDOW: u64 = 2;

/// Session chain-key length. Supplied externally (governance-held HMAC key).
pub const CHAIN_KEY_LEN: usize = 32;

/// Genesis chain head — all-zero per CLAUDE.md audit-journal convention.
pub const GENESIS_HEAD: [u8; 32] = [0u8; 32];

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum IntentLedgerError {
    #[error("GoalSpec rejected by validator: {0}")]
    GoalSpecRejected(GoalSpecError),
    #[error("duplicate (epoch={epoch}, nonce={nonce}) within dedup window")]
    DuplicateNonce { epoch: u64, nonce: String },
    #[error("epoch {epoch} is stale — current={current}, window={window}")]
    StaleEpoch {
        epoch: u64,
        current: u64,
        window: u64,
    },
    #[error("epoch {epoch} is in the future — current={current}")]
    FutureEpoch { epoch: u64, current: u64 },
    #[error("canonical serialization failed: {0}")]
    CanonicalSerFailed(String),
    #[error("epoch rewind rejected: attempted={attempted}, current={current}")]
    EpochRewind { attempted: u64, current: u64 },
    #[error("chain replay mismatch at seq={seq}")]
    ReplayMismatch { seq: u64 },
    #[error("chain key must be exactly {expected} bytes, got {got}")]
    InvalidChainKey { expected: usize, got: usize },
}

/// One admitted intent — stored verbatim so the chain can be replayed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AdmittedIntent {
    pub seq: u64,
    pub goal: GoalSpec,
    pub payload_hash_hex: String,
    pub chain_hash_hex: String,
}

/// HMAC-chained intent ledger. Not `Sync` across threads — wrap in `parking_lot::Mutex`
/// at the pipeline level if shared.
pub struct IntentLedger {
    chain_key: [u8; CHAIN_KEY_LEN],
    chain_head: [u8; 32],
    seq: u64,
    current_epoch: u64,
    dedup_window: u64,
    nonce_window: BTreeMap<(u64, String), u64>,
    entries: Vec<AdmittedIntent>,
}

impl IntentLedger {
    pub fn new(chain_key: [u8; CHAIN_KEY_LEN], initial_epoch: u64, dedup_window: u64) -> Self {
        Self {
            chain_key,
            chain_head: GENESIS_HEAD,
            seq: 0,
            current_epoch: initial_epoch,
            dedup_window: dedup_window.max(DEFAULT_DEDUP_WINDOW),
            nonce_window: BTreeMap::new(),
            entries: Vec::new(),
        }
    }

    pub fn current_epoch(&self) -> u64 {
        self.current_epoch
    }

    pub fn dedup_window(&self) -> u64 {
        self.dedup_window
    }

    pub fn chain_head(&self) -> [u8; 32] {
        self.chain_head
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn entries(&self) -> &[AdmittedIntent] {
        &self.entries
    }

    /// Advance the ledger's epoch pointer. Monotonic — rewinds are rejected.
    /// Purges `(epoch, nonce)` entries older than `new_epoch - dedup_window`.
    pub fn advance_epoch(&mut self, new_epoch: u64) -> Result<(), IntentLedgerError> {
        if new_epoch < self.current_epoch {
            return Err(IntentLedgerError::EpochRewind {
                attempted: new_epoch,
                current: self.current_epoch,
            });
        }
        self.current_epoch = new_epoch;
        let cutoff = new_epoch.saturating_sub(self.dedup_window);
        self.nonce_window.retain(|(e, _), _| *e >= cutoff);
        Ok(())
    }

    /// Admit a GoalSpec. Fail-closed on validation, replay, or epoch bounds.
    pub fn admit(&mut self, goal: GoalSpec) -> Result<AdmittedIntent, IntentLedgerError> {
        validate(&goal, None).map_err(IntentLedgerError::GoalSpecRejected)?;

        if goal.epoch > self.current_epoch {
            return Err(IntentLedgerError::FutureEpoch {
                epoch: goal.epoch,
                current: self.current_epoch,
            });
        }
        let cutoff = self.current_epoch.saturating_sub(self.dedup_window);
        if goal.epoch < cutoff {
            return Err(IntentLedgerError::StaleEpoch {
                epoch: goal.epoch,
                current: self.current_epoch,
                window: self.dedup_window,
            });
        }
        let key = (goal.epoch, goal.nonce.clone());
        if self.nonce_window.contains_key(&key) {
            return Err(IntentLedgerError::DuplicateNonce {
                epoch: goal.epoch,
                nonce: goal.nonce.clone(),
            });
        }

        let payload_bytes = canonical_bytes(&goal)?;
        let payload_hash = sha256(&payload_bytes);
        let chain_hash = chain_step(&self.chain_key, &self.chain_head, self.seq, &payload_hash);

        let entry = AdmittedIntent {
            seq: self.seq,
            goal,
            payload_hash_hex: hex::encode(payload_hash),
            chain_hash_hex: hex::encode(chain_hash),
        };

        self.chain_head = chain_hash;
        self.seq = self.seq.saturating_add(1);
        self.nonce_window.insert(key, entry.seq);
        self.entries.push(entry.clone());
        Ok(entry)
    }

    /// Replay the ledger from genesis and verify every chain hash matches.
    /// Returns the terminal chain head on success.
    pub fn verify_chain(
        chain_key: &[u8],
        entries: &[AdmittedIntent],
    ) -> Result<[u8; 32], IntentLedgerError> {
        if chain_key.len() != CHAIN_KEY_LEN {
            return Err(IntentLedgerError::InvalidChainKey {
                expected: CHAIN_KEY_LEN,
                got: chain_key.len(),
            });
        }
        let mut head = GENESIS_HEAD;
        for (idx, e) in entries.iter().enumerate() {
            let expected_seq = idx as u64;
            if e.seq != expected_seq {
                return Err(IntentLedgerError::ReplayMismatch { seq: e.seq });
            }
            let payload_bytes = canonical_bytes(&e.goal)?;
            let payload_hash = sha256(&payload_bytes);
            if hex::encode(payload_hash) != e.payload_hash_hex {
                return Err(IntentLedgerError::ReplayMismatch { seq: e.seq });
            }
            let step = chain_step(chain_key, &head, e.seq, &payload_hash);
            if hex::encode(step) != e.chain_hash_hex {
                return Err(IntentLedgerError::ReplayMismatch { seq: e.seq });
            }
            head = step;
        }
        Ok(head)
    }
}

fn canonical_bytes(goal: &GoalSpec) -> Result<Vec<u8>, IntentLedgerError> {
    serde_json::to_vec(goal).map_err(|e| IntentLedgerError::CanonicalSerFailed(e.to_string()))
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().into()
}

fn chain_step(key: &[u8], prev: &[u8; 32], seq: u64, payload_hash: &[u8; 32]) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(prev);
    mac.update(&seq.to_be_bytes());
    mac.update(payload_hash);
    let tag = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&tag);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::{catalog_v1_hash, VerbId};
    use std::collections::BTreeMap;

    fn key() -> [u8; CHAIN_KEY_LEN] {
        [7u8; CHAIN_KEY_LEN]
    }

    fn spec_with(verb: VerbId, epoch: u64, nonce: &str) -> GoalSpec {
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb,
            scope: "implementation".into(),
            title: "title".into(),
            reason: None,
            args: BTreeMap::new(),
            confirm_token: Some("tok".into()),
            nonce: nonce.into(),
            epoch,
        }
    }

    #[test]
    fn admits_and_chains_sequentially() {
        let mut l = IntentLedger::new(key(), 10, DEFAULT_DEDUP_WINDOW);
        let a = l
            .admit(spec_with(
                VerbId::AuthorityResolve,
                10,
                &hex::encode([1u8; 16]),
            ))
            .expect("a");
        let b = l
            .admit(spec_with(
                VerbId::LedgerTokenMint,
                10,
                &hex::encode([2u8; 16]),
            ))
            .expect("b");
        assert_eq!(a.seq, 0);
        assert_eq!(b.seq, 1);
        assert_ne!(a.chain_hash_hex, b.chain_hash_hex);
        assert_eq!(l.entries().len(), 2);
    }

    #[test]
    fn rejects_duplicate_nonce_within_window() {
        let mut l = IntentLedger::new(key(), 10, DEFAULT_DEDUP_WINDOW);
        let n = hex::encode([9u8; 16]);
        l.admit(spec_with(VerbId::AuthorityResolve, 10, &n))
            .expect("ok");
        let err = l
            .admit(spec_with(VerbId::AuthorityResolve, 10, &n))
            .unwrap_err();
        assert_eq!(
            err,
            IntentLedgerError::DuplicateNonce {
                epoch: 10,
                nonce: n,
            }
        );
    }

    #[test]
    fn rejects_future_epoch() {
        let mut l = IntentLedger::new(key(), 10, DEFAULT_DEDUP_WINDOW);
        let err = l
            .admit(spec_with(
                VerbId::AuthorityResolve,
                11,
                &hex::encode([1u8; 16]),
            ))
            .unwrap_err();
        assert!(matches!(err, IntentLedgerError::FutureEpoch { .. }));
    }

    #[test]
    fn rejects_stale_epoch_outside_window() {
        let mut l = IntentLedger::new(key(), 10, DEFAULT_DEDUP_WINDOW);
        // window=2 → cutoff=8, so epoch 7 is stale.
        let err = l
            .admit(spec_with(
                VerbId::AuthorityResolve,
                7,
                &hex::encode([1u8; 16]),
            ))
            .unwrap_err();
        assert!(matches!(err, IntentLedgerError::StaleEpoch { .. }));
    }

    #[test]
    fn admits_within_window_after_advance() {
        let mut l = IntentLedger::new(key(), 10, DEFAULT_DEDUP_WINDOW);
        l.advance_epoch(12).expect("advance");
        // window=2, epoch 10 is now cutoff, still admissible.
        l.admit(spec_with(
            VerbId::AuthorityResolve,
            10,
            &hex::encode([1u8; 16]),
        ))
        .expect("ok");
    }

    #[test]
    fn advance_epoch_rejects_rewind() {
        let mut l = IntentLedger::new(key(), 10, DEFAULT_DEDUP_WINDOW);
        let err = l.advance_epoch(9).unwrap_err();
        assert_eq!(
            err,
            IntentLedgerError::EpochRewind {
                attempted: 9,
                current: 10,
            }
        );
    }

    #[test]
    fn advance_epoch_purges_stale_nonces() {
        let mut l = IntentLedger::new(key(), 10, DEFAULT_DEDUP_WINDOW);
        let n = hex::encode([1u8; 16]);
        l.admit(spec_with(VerbId::AuthorityResolve, 10, &n))
            .expect("ok");
        // Advance past window: cutoff = 20 - 2 = 18, so epoch-10 nonce purged.
        l.advance_epoch(20).expect("advance");
        // Same (epoch=10, nonce) is now stale, not a dup — error is StaleEpoch.
        let err = l
            .admit(spec_with(VerbId::AuthorityResolve, 10, &n))
            .unwrap_err();
        assert!(matches!(err, IntentLedgerError::StaleEpoch { .. }));
    }

    #[test]
    fn chain_replay_verifies_from_genesis() {
        let mut l = IntentLedger::new(key(), 10, DEFAULT_DEDUP_WINDOW);
        l.admit(spec_with(
            VerbId::AuthorityResolve,
            10,
            &hex::encode([1u8; 16]),
        ))
        .expect("a");
        l.admit(spec_with(
            VerbId::LedgerTokenMint,
            10,
            &hex::encode([2u8; 16]),
        ))
        .expect("b");
        let head = IntentLedger::verify_chain(&key(), l.entries()).expect("replay");
        assert_eq!(head, l.chain_head());
    }

    #[test]
    fn chain_replay_detects_tamper() {
        let mut l = IntentLedger::new(key(), 10, DEFAULT_DEDUP_WINDOW);
        l.admit(spec_with(
            VerbId::AuthorityResolve,
            10,
            &hex::encode([1u8; 16]),
        ))
        .expect("a");
        let mut tampered = l.entries().to_vec();
        tampered[0].goal.title = "HIJACKED".into();
        let err = IntentLedger::verify_chain(&key(), &tampered).unwrap_err();
        assert!(matches!(err, IntentLedgerError::ReplayMismatch { .. }));
    }

    #[test]
    fn invalid_goal_spec_rejected_before_chaining() {
        let mut l = IntentLedger::new(key(), 10, DEFAULT_DEDUP_WINDOW);
        let mut bad = spec_with(VerbId::LedgerTokenMint, 10, &hex::encode([1u8; 16]));
        bad.confirm_token = None;
        let err = l.admit(bad).unwrap_err();
        assert!(matches!(err, IntentLedgerError::GoalSpecRejected(_)));
        assert_eq!(l.entries().len(), 0, "rejected goal must not chain");
    }

    #[test]
    fn dedup_window_floor_enforced() {
        // Request window=0 — ledger must clamp to DEFAULT_DEDUP_WINDOW (2).
        let l = IntentLedger::new(key(), 100, 0);
        assert_eq!(l.dedup_window(), DEFAULT_DEDUP_WINDOW);
    }
}
