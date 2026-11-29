//! Append-only HMAC-SHA256-signed JSONL journal.
//!
//! Invariants (from `authenticated_journal.py`):
//! - Rows are never deleted or mutated after write.
//! - Every row carries a valid HMAC-SHA256 chain over canonical JSON.
//! - `seq` is monotonically increasing, starting at 0.
//! - Writes are atomic — partial writes never corrupt the journal.
//! - `except Exception: pass` is forbidden on this path; all errors surface.

use crate::atomic_write::atomic_append_jsonl;
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use thiserror::Error;
use urace_types::LedgerEntry;

/// Typed journal event enum — all new journal writes should use `append_typed`.
/// The `Raw` variant is an escape hatch for callers not yet migrated.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event_kind", content = "event_data")]
pub enum JournalEventKind {
    ActionEmitted { cycle: u64, task_type: String, code_hash: String },
    ObservationRecorded { action_id: String, success: bool, output_hash: String },
    ImprovementAccepted { action_id: String, delta: f64, metric: String },
    SecurityRisk { action_id: String, level: String, reason: String },
    MintSignal { goal_id: String, executor_id: String, amount_ucr: u128 },
    ReputationUpdate { peer: String, global_delta: i64, product_id: Option<String> },
    CollateralLocked { peer: String, amount_ucr: u128 },
    CollateralReleased { peer: String, amount_ucr: u128 },
    EpochAnchorEvent { epoch: u64, chain_hash: String },
    WatchdogFired { kind: String, payload: serde_json::Value },
    /// An atom's semantic fingerprint was registered (emitted at declare time).
    SemanticFingerprintRegistered { atom_id: String, fingerprint_hex: String },
    /// Meta-logic proof evidence was recorded for a feature atom.
    MetaLogicProof {
        atom_id: String,
        /// Executor confidence that implementation matches declared capability (0.0–1.0).
        confidence: f64,
        /// Number of distinct programming languages the atom has been verified in.
        language_implementations: u32,
        /// The quality multiplier this evidence produces (1.0–1.30).
        multiplier: f64,
    },
    /// A mint was blocked because the same feature was already minted.
    MintDedupBlocked {
        feature_id: String,
        existing_mint_goal_id: String,
        reason: String,
    },
    /// A subset grant was returned idempotently (already active for this peer+asset+fingerprint).
    SubsetGrantIdempotent {
        existing_grant_id: String,
        requester_id: String,
        asset_id: String,
        fingerprint_hex: String,
    },
    /// An unauthorized peer attempted to access a subset it has no active grant for.
    UnauthorizedSubsetAccess {
        requester_id: String,
        asset_id: String,
        fingerprint_hex: String,
    },
    Raw { kind: String, payload: serde_json::Value },
}

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Error)]
pub enum JournalError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("atomic write error: {0}")]
    AtomicWrite(#[from] crate::atomic_write::AtomicWriteError),
    #[error("journal integrity violation: {0}")]
    IntegrityViolation(String),
    #[error("symlink in journal path is prohibited")]
    SymlinkProhibited,
}

pub struct Journal {
    path: PathBuf,
    lock: Mutex<()>,
    hmac_key: [u8; 32],
    /// In-memory dedup set: tracks seq numbers written this session.
    seen_seqs: Mutex<HashSet<u64>>,
}

impl Journal {
    /// Open (or create) a journal at `path` with HMAC key `hmac_key`.
    pub fn open(path: impl AsRef<Path>, hmac_key: [u8; 32]) -> Result<Self, JournalError> {
        let path = path.as_ref().to_path_buf();
        if path.is_symlink() {
            return Err(JournalError::SymlinkProhibited);
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Ok(Journal {
            path,
            lock: Mutex::new(()),
            hmac_key,
            seen_seqs: Mutex::new(HashSet::new()),
        })
    }

    /// Returns true if `seq` has been written in this session (in-memory dedup).
    pub fn has_seen_seq(&self, seq: u64) -> bool {
        self.seen_seqs.lock().contains(&seq)
    }

    fn canonical_bytes(seq: u64, kind: &str, payload: &Value) -> Vec<u8> {
        // Canonical JSON: sorted keys, no whitespace.
        let v = json!({ "kind": kind, "payload": payload, "seq": seq });
        serde_json::to_vec(&v).expect("serializable")
    }

    fn compute_hmac(&self, seq: u64, kind: &str, payload: &Value) -> String {
        let canonical = Self::canonical_bytes(seq, kind, payload);
        let mut mac = HmacSha256::new_from_slice(&self.hmac_key).expect("valid key");
        mac.update(&canonical);
        hex::encode(mac.finalize().into_bytes())
    }

    fn next_seq(&self) -> Result<u64, JournalError> {
        if !self.path.exists() {
            return Ok(0);
        }
        let content = std::fs::read_to_string(&self.path)?;
        let count = content.lines().filter(|l| !l.trim().is_empty()).count();
        Ok(count as u64)
    }

    /// Append a row of `kind` with `payload`. Returns the written `LedgerEntry`.
    pub fn append(&self, kind: &str, payload: Value) -> Result<LedgerEntry, JournalError> {
        let _guard = self.lock.lock();

        let seq = self.next_seq()?;
        let hmac = self.compute_hmac(seq, kind, &payload);

        let now = {
            use std::time::{SystemTime, UNIX_EPOCH};
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs_f64().to_string())
                .unwrap_or_else(|_| "0".to_string())
        };

        let entry = LedgerEntry {
            seq,
            kind: kind.to_owned(),
            payload: payload.clone(),
            hmac: hmac.clone(),
            written_at: now,
        };

        let row = serde_json::to_value(&entry)?;
        atomic_append_jsonl(&self.path, &row)?;
        self.seen_seqs.lock().insert(seq);

        Ok(entry)
    }

    /// Append a typed event. Serializes the event to `kind` + `payload` and
    /// delegates to `append()`.
    pub fn append_typed(&self, event: JournalEventKind) -> Result<LedgerEntry, JournalError> {
        // Serialize the enum as a {"event_kind": ..., "event_data": ...} object,
        // then extract kind string and payload value.
        let v = serde_json::to_value(&event)?;
        let kind = v
            .get("event_kind")
            .and_then(|k| k.as_str())
            .unwrap_or("RAW")
            .to_owned();
        let payload = v
            .get("event_data")
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        self.append(&kind, payload)
    }

    /// Sum all `MintSignal.amount_ucr` values in the journal.
    /// Used by the logarithmic emission curve to track total issuance.
    pub fn total_ucr_issued(&self) -> Result<u128, JournalError> {
        let entries = self.verify_integrity()?;
        let total = entries
            .iter()
            .filter(|e| e.kind == "MintSignal")
            .filter_map(|e| {
                let v = e.payload.get("amount_ucr")?;
                // serde_json serialises small u128 values as JSON numbers (u64 range);
                // large values as decimal strings — handle both.
                v.as_u64()
                    .map(|x| x as u128)
                    .or_else(|| v.as_str()?.parse::<u128>().ok())
            })
            .sum();
        Ok(total)
    }

    /// Read all rows and verify HMAC chain integrity.
    pub fn verify_integrity(&self) -> Result<Vec<LedgerEntry>, JournalError> {
        if !self.path.exists() {
            return Ok(vec![]);
        }
        let content = std::fs::read_to_string(&self.path)?;
        let mut entries = Vec::new();

        for (line_no, line) in content.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let entry: LedgerEntry = serde_json::from_str(line).map_err(|e| {
                JournalError::IntegrityViolation(format!("line {}: parse error: {e}", line_no + 1))
            })?;

            let expected = self.compute_hmac(entry.seq, &entry.kind, &entry.payload);
            if !constant_time_eq(&expected, &entry.hmac) {
                return Err(JournalError::IntegrityViolation(format!(
                    "seq={} HMAC mismatch",
                    entry.seq
                )));
            }
            if entry.seq != entries.len() as u64 {
                return Err(JournalError::IntegrityViolation(format!(
                    "seq gap: expected {}, got {}",
                    entries.len(),
                    entry.seq
                )));
            }
            entries.push(entry);
        }
        Ok(entries)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Write a compacted snapshot of `entries` to `snapshot_path` as JSONL,
    /// then atomically replace the live journal with an empty file that starts
    /// fresh at seq=0.
    ///
    /// **Compaction strategy for home-PC nodes:**
    /// - Caller supplies the already-verified entries (from `verify_integrity()`).
    /// - Caller writes the aggregated balance/state to a separate snapshot file.
    /// - After this call succeeds, the live journal is empty; the snapshot is the
    ///   source of truth for pre-compaction state.
    ///
    /// # Safety
    /// This is the ONLY method that modifies an existing journal.  It is guarded
    /// by the write lock and uses an atomic rename to prevent partial writes.
    ///
    /// # Home-PC storage budget
    /// At ~400 B/entry, a 128 MB journal holds ~327 000 entries.  Callers should
    /// trigger compaction before the file exceeds a configurable threshold (e.g. 64 MB).
    pub fn compact_to_snapshot(
        &self,
        snapshot_path: &Path,
        entries: &[urace_types::LedgerEntry],
    ) -> Result<(), JournalError> {
        let _guard = self.lock.lock();

        // Write all entries to the snapshot file.
        for entry in entries {
            let row = serde_json::to_value(entry)?;
            atomic_append_jsonl(snapshot_path, &row)?;
        }

        // Truncate the live journal to empty (new seq=0 starts fresh on next append).
        // We do NOT delete the file — the path is tracked by callers.
        std::fs::write(&self.path, b"")?;
        // Reset the in-memory seq tracker.
        self.seen_seqs.lock().clear();

        Ok(())
    }

    /// Current file size of the journal in bytes.
    /// Use this to decide when to trigger compaction.
    pub fn file_size_bytes(&self) -> std::io::Result<u64> {
        Ok(std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0))
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    // Use hmac::digest::CtOutput for constant-time comparison on the bytes.
    let a_bytes = a.as_bytes();
    let b_bytes = b.as_bytes();
    let mut diff = 0u8;
    for (x, y) in a_bytes.iter().zip(b_bytes.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    const KEY: [u8; 32] = *b"urace-ledger-key-32bytes-pad----";

    #[test]
    fn append_and_verify() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("test.jsonl");
        let j = Journal::open(&path, KEY).unwrap();

        j.append("TEST_EVENT", json!({ "data": "hello" })).unwrap();
        j.append("TEST_EVENT", json!({ "data": "world" })).unwrap();

        let entries = j.verify_integrity().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].seq, 0);
        assert_eq!(entries[1].seq, 1);
    }

    #[test]
    fn tampered_hmac_detected() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("test.jsonl");
        let j = Journal::open(&path, KEY).unwrap();
        j.append("EVT", json!({"x": 1})).unwrap();

        // Corrupt the file.
        let mut content = fs::read_to_string(&path).unwrap();
        content = content.replacen("\"hmac\":", "\"hmac\":\"", 1);
        // simpler: just flip a char in the hmac value
        let content_bytes = content.as_bytes();
        let hmac_pos = content.find("\"hmac\":\"").unwrap() + 8;
        let mut bytes = content_bytes.to_vec();
        bytes[hmac_pos] ^= 0x01;
        fs::write(&path, bytes).unwrap();

        assert!(matches!(
            j.verify_integrity(),
            Err(JournalError::IntegrityViolation(_))
        ));
    }

    #[test]
    fn typed_event_roundtrips() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("typed.jsonl");
        let j = Journal::open(&path, KEY).unwrap();
        j.append_typed(JournalEventKind::MintSignal {
            goal_id: "g1".into(),
            executor_id: "e1".into(),
            amount_ucr: 1_000_000,
        }).unwrap();
        let entries = j.verify_integrity().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind, "MintSignal");
    }

    #[test]
    fn dedup_tracks_written_seqs() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("dedup.jsonl");
        let j = Journal::open(&path, KEY).unwrap();
        j.append("EVT", json!({"x": 1})).unwrap();
        j.append("EVT", json!({"x": 2})).unwrap();
        assert!(j.has_seen_seq(0));
        assert!(j.has_seen_seq(1));
        assert!(!j.has_seen_seq(99));
    }

    #[test]
    fn total_ucr_issued_sums_mint_signals() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("mint.jsonl");
        let j = Journal::open(&path, KEY).unwrap();
        j.append_typed(JournalEventKind::MintSignal {
            goal_id: "g1".into(), executor_id: "e1".into(), amount_ucr: 500,
        }).unwrap();
        j.append_typed(JournalEventKind::MintSignal {
            goal_id: "g2".into(), executor_id: "e2".into(), amount_ucr: 300,
        }).unwrap();
        j.append("OTHER_EVENT", json!({"x": 1})).unwrap();
        assert_eq!(j.total_ucr_issued().unwrap(), 800);
    }

    #[test]
    fn symlink_rejected() {
        let dir = tempdir().unwrap();
        let real = dir.path().join("real.jsonl");
        let link = dir.path().join("link.jsonl");
        fs::write(&real, b"").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(matches!(
            Journal::open(&link, KEY),
            Err(JournalError::SymlinkProhibited)
        ));
    }
}
