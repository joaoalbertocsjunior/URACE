//! Drift outcome journal — Drift #F.
//!
//! Append-only HMAC-SHA256-chained JSONL log of every drift bond resolution.
//! One event per call to `DriftBondLedger::resolve`. Records bond id, class,
//! principal, resolver, posted_at_epoch, resolved_at_epoch, bond state before/
//! after, and the `DriftOutcome` variant.
//!
//! Replay must be byte-identical: no wall clock, no `HashMap`, no float. All
//! fields come from the caller; the journal is a pure sink.
//!
//! # Separation of duties
//! The journal records `posted_by` and `resolver` as distinct fields so an
//! auditor can enforce the invariant `principal != resolver` after the fact.
//! The ledger itself refuses self-resolution at `DriftBondLedger::resolve`;
//! the journal is defense-in-depth.
//!
//! # Signature scheme
//! HMAC-SHA256 over the canonical bytes:
//! `index || prev_mac || len(payload) || payload`
//! where `payload` is the canonical JSON of the event. First entry has
//! `prev_mac = [0u8; 32]`.

use crate::atomic_write::{atomic_append_jsonl, AtomicWriteError};
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::path::{Path, PathBuf};
use thiserror::Error;
use urace_config::CapabilityClass;
use urace_economics::{BondState, DriftBondOutcome};

type HmacSha256 = Hmac<Sha256>;

/// One journal entry. The `mac` is HMAC-SHA256 over
/// `index || prev_mac || len(canonical_payload) || canonical_payload` with the
/// journal's HMAC key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriftOutcomeEntry {
    pub index: u64,
    pub bond_id: u64,
    pub class: CapabilityClass,
    pub principal: String,
    pub resolver: String,
    pub posted_at_epoch: u64,
    pub resolved_at_epoch: u64,
    pub state_before: BondState,
    pub state_after: BondState,
    pub outcome: DriftBondOutcome,
    /// Hex-encoded 32-byte HMAC. Chains to previous entry via `prev_mac` input.
    pub mac: String,
    /// Hex-encoded 32-byte HMAC of the previous entry; zeroed for index 0.
    pub prev_mac: String,
}

#[derive(Debug, Error)]
pub enum DriftOutcomeJournalError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("atomic write error: {0}")]
    AtomicWrite(#[from] AtomicWriteError),
    #[error("integrity violation: {0}")]
    IntegrityViolation(String),
    #[error("empty HMAC key is rejected")]
    EmptyKey,
    #[error("self-resolution prohibited: principal={0} resolver={0}")]
    SelfResolution(String),
    #[error("resolved_at_epoch {resolved} precedes posted_at_epoch {posted}")]
    EpochBackwards { posted: u64, resolved: u64 },
    #[error("symlink in journal path is prohibited")]
    SymlinkProhibited,
}

/// HMAC-chained drift outcome journal.
#[derive(Debug)]
pub struct DriftOutcomeJournal {
    path: PathBuf,
    hmac_key: [u8; 32],
    lock: Mutex<State>,
}

#[derive(Debug)]
struct State {
    next_index: u64,
    last_mac: [u8; 32],
}

impl DriftOutcomeJournal {
    /// Open or create a journal at `path`. Empty HMAC keys are rejected (fail
    /// closed: a journal with no key is not tamper-evident).
    pub fn open(
        path: impl AsRef<Path>,
        hmac_key: [u8; 32],
    ) -> Result<Self, DriftOutcomeJournalError> {
        if hmac_key.iter().all(|&b| b == 0) {
            return Err(DriftOutcomeJournalError::EmptyKey);
        }
        let path = path.as_ref().to_path_buf();
        if path.is_symlink() {
            return Err(DriftOutcomeJournalError::SymlinkProhibited);
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let (next_index, last_mac) = Self::scan_tail(&path, &hmac_key)?;
        Ok(Self {
            path,
            hmac_key,
            lock: Mutex::new(State {
                next_index,
                last_mac,
            }),
        })
    }

    /// Canonical bytes over which the HMAC is computed.
    fn canonical_input(index: u64, prev_mac: &[u8; 32], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + 32 + 8 + payload.len());
        out.extend_from_slice(&index.to_be_bytes());
        out.extend_from_slice(prev_mac);
        out.extend_from_slice(&(payload.len() as u64).to_be_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn compute_mac(key: &[u8; 32], input: &[u8]) -> [u8; 32] {
        let mut mac = HmacSha256::new_from_slice(key).expect("valid key length");
        mac.update(input);
        let out = mac.finalize().into_bytes();
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&out);
        arr
    }

    /// Canonical payload: the entry serialized with `mac` + `prev_mac` fields
    /// blanked. This keeps the MAC input stable regardless of field order.
    fn canonical_payload(
        index: u64,
        bond_id: u64,
        class: &CapabilityClass,
        principal: &str,
        resolver: &str,
        posted_at_epoch: u64,
        resolved_at_epoch: u64,
        state_before: &BondState,
        state_after: &BondState,
        outcome: &DriftBondOutcome,
    ) -> Result<Vec<u8>, serde_json::Error> {
        let v = serde_json::json!({
            "index": index,
            "bond_id": bond_id,
            "class": class,
            "principal": principal,
            "resolver": resolver,
            "posted_at_epoch": posted_at_epoch,
            "resolved_at_epoch": resolved_at_epoch,
            "state_before": state_before,
            "state_after": state_after,
            "outcome": outcome,
        });
        serde_json::to_vec(&v)
    }

    /// Append one outcome entry. Enforces separation of duties and non-regressing
    /// epoch. Returns the written entry.
    #[allow(clippy::too_many_arguments)]
    pub fn append(
        &self,
        bond_id: u64,
        class: CapabilityClass,
        principal: &str,
        resolver: &str,
        posted_at_epoch: u64,
        resolved_at_epoch: u64,
        state_before: BondState,
        state_after: BondState,
        outcome: DriftBondOutcome,
    ) -> Result<DriftOutcomeEntry, DriftOutcomeJournalError> {
        if principal == resolver {
            return Err(DriftOutcomeJournalError::SelfResolution(principal.into()));
        }
        if resolved_at_epoch < posted_at_epoch {
            return Err(DriftOutcomeJournalError::EpochBackwards {
                posted: posted_at_epoch,
                resolved: resolved_at_epoch,
            });
        }
        let mut state = self.lock.lock();
        let index = state.next_index;
        let prev_mac = state.last_mac;
        let payload = Self::canonical_payload(
            index,
            bond_id,
            &class,
            principal,
            resolver,
            posted_at_epoch,
            resolved_at_epoch,
            &state_before,
            &state_after,
            &outcome,
        )?;
        let input = Self::canonical_input(index, &prev_mac, &payload);
        let mac_bytes = Self::compute_mac(&self.hmac_key, &input);
        let entry = DriftOutcomeEntry {
            index,
            bond_id,
            class,
            principal: principal.to_owned(),
            resolver: resolver.to_owned(),
            posted_at_epoch,
            resolved_at_epoch,
            state_before,
            state_after,
            outcome,
            mac: hex::encode(mac_bytes),
            prev_mac: hex::encode(prev_mac),
        };
        let row = serde_json::to_value(&entry)?;
        atomic_append_jsonl(&self.path, &row)?;
        state.next_index = index + 1;
        state.last_mac = mac_bytes;
        Ok(entry)
    }

    /// Read + verify the entire chain. Returns all entries in order.
    pub fn verify_chain(&self) -> Result<Vec<DriftOutcomeEntry>, DriftOutcomeJournalError> {
        Self::verify_path(&self.path, &self.hmac_key)
    }

    fn verify_path(
        path: &Path,
        key: &[u8; 32],
    ) -> Result<Vec<DriftOutcomeEntry>, DriftOutcomeJournalError> {
        if !path.exists() {
            return Ok(vec![]);
        }
        let content = std::fs::read_to_string(path)?;
        let mut entries = Vec::new();
        let mut expected_prev = [0u8; 32];
        for (lineno, line) in content.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let entry: DriftOutcomeEntry = serde_json::from_str(line).map_err(|e| {
                DriftOutcomeJournalError::IntegrityViolation(format!(
                    "line {}: parse: {e}",
                    lineno + 1
                ))
            })?;
            if entry.index != entries.len() as u64 {
                return Err(DriftOutcomeJournalError::IntegrityViolation(format!(
                    "index gap: expected {}, got {}",
                    entries.len(),
                    entry.index
                )));
            }
            let claimed_prev = hex::decode(&entry.prev_mac).map_err(|e| {
                DriftOutcomeJournalError::IntegrityViolation(format!(
                    "line {}: prev_mac hex: {e}",
                    lineno + 1
                ))
            })?;
            if claimed_prev.as_slice() != expected_prev {
                return Err(DriftOutcomeJournalError::IntegrityViolation(format!(
                    "index {}: prev_mac chain break",
                    entry.index
                )));
            }
            let payload = Self::canonical_payload(
                entry.index,
                entry.bond_id,
                &entry.class,
                &entry.principal,
                &entry.resolver,
                entry.posted_at_epoch,
                entry.resolved_at_epoch,
                &entry.state_before,
                &entry.state_after,
                &entry.outcome,
            )?;
            let input = Self::canonical_input(entry.index, &expected_prev, &payload);
            let want = Self::compute_mac(key, &input);
            let got = hex::decode(&entry.mac).map_err(|e| {
                DriftOutcomeJournalError::IntegrityViolation(format!(
                    "line {}: mac hex: {e}",
                    lineno + 1
                ))
            })?;
            if got.as_slice() != want {
                return Err(DriftOutcomeJournalError::IntegrityViolation(format!(
                    "index {}: MAC mismatch",
                    entry.index
                )));
            }
            expected_prev = want;
            entries.push(entry);
        }
        Ok(entries)
    }

    fn scan_tail(path: &Path, key: &[u8; 32]) -> Result<(u64, [u8; 32]), DriftOutcomeJournalError> {
        let entries = Self::verify_path(path, key)?;
        let next_index = entries.len() as u64;
        let last_mac = if let Some(tail) = entries.last() {
            let mut arr = [0u8; 32];
            let bytes = hex::decode(&tail.mac).map_err(|e| {
                DriftOutcomeJournalError::IntegrityViolation(format!("tail mac hex: {e}"))
            })?;
            arr.copy_from_slice(&bytes);
            arr
        } else {
            [0u8; 32]
        };
        Ok((next_index, last_mac))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn len(&self) -> u64 {
        self.lock.lock().next_index
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const KEY: [u8; 32] = *b"drift-outcome-journal-key-32byte";

    fn sample_outcome() -> DriftBondOutcome {
        DriftBondOutcome::WarnOnly { drift_bps: 12 }
    }

    #[test]
    fn empty_key_rejected() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let err = DriftOutcomeJournal::open(&path, [0u8; 32]).unwrap_err();
        assert!(matches!(err, DriftOutcomeJournalError::EmptyKey));
    }

    #[test]
    fn append_single_then_verify() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let j = DriftOutcomeJournal::open(&path, KEY).unwrap();
        let e = j
            .append(
                1,
                CapabilityClass::Execution,
                "alice",
                "bob",
                10,
                11,
                BondState::Posted,
                BondState::Resolved,
                sample_outcome(),
            )
            .unwrap();
        assert_eq!(e.index, 0);
        assert_eq!(e.prev_mac, hex::encode([0u8; 32]));
        let chain = j.verify_chain().unwrap();
        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].mac, e.mac);
    }

    #[test]
    fn chain_linkage_tight() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let j = DriftOutcomeJournal::open(&path, KEY).unwrap();
        let a = j
            .append(
                1,
                CapabilityClass::Execution,
                "a",
                "b",
                1,
                2,
                BondState::Posted,
                BondState::Resolved,
                sample_outcome(),
            )
            .unwrap();
        let c = j
            .append(
                2,
                CapabilityClass::Composition,
                "a",
                "b",
                3,
                4,
                BondState::Posted,
                BondState::Slashed,
                DriftBondOutcome::Shortfall {
                    drift_bps: 5000,
                    slash_units: 100,
                },
            )
            .unwrap();
        assert_eq!(c.prev_mac, a.mac);
        assert_eq!(j.verify_chain().unwrap().len(), 2);
    }

    #[test]
    fn replay_deterministic() {
        let dir = tempdir().unwrap();
        let p1 = dir.path().join("a.jsonl");
        let p2 = dir.path().join("b.jsonl");
        let j1 = DriftOutcomeJournal::open(&p1, KEY).unwrap();
        let j2 = DriftOutcomeJournal::open(&p2, KEY).unwrap();
        for i in 0..4u64 {
            let args = (
                i,
                CapabilityClass::Execution,
                "a",
                "b",
                i,
                i + 1,
                BondState::Posted,
                BondState::Resolved,
                DriftBondOutcome::WarnOnly {
                    drift_bps: i as u32,
                },
            );
            j1.append(
                args.0,
                args.1,
                args.2,
                args.3,
                args.4,
                args.5,
                args.6,
                args.7,
                args.8.clone(),
            )
            .unwrap();
            j2.append(
                args.0, args.1, args.2, args.3, args.4, args.5, args.6, args.7, args.8,
            )
            .unwrap();
        }
        let e1 = j1.verify_chain().unwrap();
        let e2 = j2.verify_chain().unwrap();
        assert_eq!(e1.len(), e2.len());
        for (x, y) in e1.iter().zip(e2.iter()) {
            assert_eq!(x.mac, y.mac, "MAC must be byte-identical across replays");
        }
    }

    #[test]
    fn tamper_detected() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let j = DriftOutcomeJournal::open(&path, KEY).unwrap();
        j.append(
            1,
            CapabilityClass::Execution,
            "a",
            "b",
            1,
            2,
            BondState::Posted,
            BondState::Resolved,
            sample_outcome(),
        )
        .unwrap();
        // Flip one byte in the file.
        let mut raw = std::fs::read(&path).unwrap();
        let pos = raw.iter().position(|&b| b == b'b').unwrap();
        raw[pos] = b'c';
        std::fs::write(&path, raw).unwrap();
        let err = j.verify_chain().unwrap_err();
        assert!(matches!(
            err,
            DriftOutcomeJournalError::IntegrityViolation(_)
        ));
    }

    #[test]
    fn self_resolution_rejected() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let j = DriftOutcomeJournal::open(&path, KEY).unwrap();
        let err = j
            .append(
                1,
                CapabilityClass::Execution,
                "same",
                "same",
                1,
                2,
                BondState::Posted,
                BondState::Resolved,
                sample_outcome(),
            )
            .unwrap_err();
        assert!(matches!(err, DriftOutcomeJournalError::SelfResolution(_)));
    }

    #[test]
    fn epoch_backwards_rejected() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let j = DriftOutcomeJournal::open(&path, KEY).unwrap();
        let err = j
            .append(
                1,
                CapabilityClass::Execution,
                "a",
                "b",
                5,
                4,
                BondState::Posted,
                BondState::Resolved,
                sample_outcome(),
            )
            .unwrap_err();
        assert!(matches!(
            err,
            DriftOutcomeJournalError::EpochBackwards { .. }
        ));
    }

    #[test]
    fn reopen_resumes_chain() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let tail_mac = {
            let j = DriftOutcomeJournal::open(&path, KEY).unwrap();
            let a = j
                .append(
                    1,
                    CapabilityClass::Execution,
                    "a",
                    "b",
                    1,
                    2,
                    BondState::Posted,
                    BondState::Resolved,
                    sample_outcome(),
                )
                .unwrap();
            a.mac
        };
        let j2 = DriftOutcomeJournal::open(&path, KEY).unwrap();
        let b = j2
            .append(
                2,
                CapabilityClass::Execution,
                "a",
                "b",
                3,
                4,
                BondState::Posted,
                BondState::Resolved,
                sample_outcome(),
            )
            .unwrap();
        assert_eq!(b.index, 1);
        assert_eq!(b.prev_mac, tail_mac);
        assert_eq!(j2.verify_chain().unwrap().len(), 2);
    }

    #[test]
    fn wrong_key_fails_verify() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        {
            let j = DriftOutcomeJournal::open(&path, KEY).unwrap();
            j.append(
                1,
                CapabilityClass::Execution,
                "a",
                "b",
                1,
                2,
                BondState::Posted,
                BondState::Resolved,
                sample_outcome(),
            )
            .unwrap();
        }
        let other_key = *b"zrift-outcome-journal-key-32byte";
        let err = DriftOutcomeJournal::open(&path, other_key).unwrap_err();
        assert!(matches!(
            err,
            DriftOutcomeJournalError::IntegrityViolation(_)
        ));
    }

    #[test]
    fn serde_roundtrip_entry() {
        let e = DriftOutcomeEntry {
            index: 7,
            bond_id: 42,
            class: CapabilityClass::Composition,
            principal: "alice".into(),
            resolver: "bob".into(),
            posted_at_epoch: 100,
            resolved_at_epoch: 101,
            state_before: BondState::Posted,
            state_after: BondState::Slashed,
            outcome: DriftBondOutcome::Shortfall {
                drift_bps: 8000,
                slash_units: 500,
            },
            mac: hex::encode([1u8; 32]),
            prev_mac: hex::encode([2u8; 32]),
        };
        let s = serde_json::to_string(&e).unwrap();
        let back: DriftOutcomeEntry = serde_json::from_str(&s).unwrap();
        assert_eq!(e, back);
    }

    #[test]
    fn symlink_path_rejected() {
        let dir = tempdir().unwrap();
        let real = dir.path().join("real.jsonl");
        let link = dir.path().join("link.jsonl");
        std::fs::write(&real, b"").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let err = DriftOutcomeJournal::open(&link, KEY).unwrap_err();
        assert!(matches!(err, DriftOutcomeJournalError::SymlinkProhibited));
    }
}
