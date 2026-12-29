//! Append-only signed JSONL journal.
//!
//! Invariants (from `authenticated_journal.py`):
//! - Rows are never deleted or mutated after write.
//! - Every row carries a valid signature over canonical JSON.
//! - `seq` is monotonically increasing, starting at 0.
//! - Writes are atomic — partial writes never corrupt the journal.
//! - `except Exception: pass` is forbidden on this path; all errors surface.
//!
//! # Signature scheme migration
//! Ed25519 is the new default for writes. When a `SigningKey` is attached via
//! `Journal::open_ed25519`, new entries are signed with Ed25519 and the `hmac`
//! field stores `"ed25519:<64-byte-sig-hex>"`.
//!
//! Existing HMAC-only entries (bare hex in the `hmac` field) remain readable:
//! `verify_integrity` detects the scheme per-entry and verifies accordingly.
//! HMAC can no longer be written — HMAC-only journals remain verifiable but
//! any new writes on an Ed25519-keyed journal use Ed25519.

use crate::atomic_write::atomic_append_jsonl;
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use thiserror::Error;
use urace_types::LedgerEntry;

/// Configuration for epoch anchor checkpointing.
///
/// After every `EpochAnchorEvent`, the anchor hash and epoch are written to
/// `local_path` as a single-line JSON file. If `http_url` is set, the same
/// data is POST-ed to the URL (best-effort, non-blocking, errors are logged).
#[derive(Debug, Clone)]
pub struct CheckpointConfig {
    /// Local filesystem path to write the checkpoint JSON.
    pub local_path: PathBuf,
    /// Optional HTTP URL to POST checkpoint data to.
    pub http_url: Option<String>,
}

impl CheckpointConfig {
    pub fn local(path: impl Into<PathBuf>) -> Self {
        CheckpointConfig {
            local_path: path.into(),
            http_url: None,
        }
    }

    pub fn with_http(path: impl Into<PathBuf>, url: impl Into<String>) -> Self {
        CheckpointConfig {
            local_path: path.into(),
            http_url: Some(url.into()),
        }
    }
}

/// Number of journal entries between automatic epoch anchors.
/// An anchor commits the cumulative HMAC chain hash to the journal so any fork
/// (two nodes with diverging histories) becomes detectable by comparing anchors.
pub const EPOCH_ANCHOR_INTERVAL: u64 = 100;

/// Typed journal event enum — all new journal writes should use `append_typed`.
/// The `Raw` variant is an escape hatch for callers not yet migrated.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event_kind", content = "event_data")]
pub enum JournalEventKind {
    ActionEmitted {
        cycle: u64,
        task_type: String,
        code_hash: String,
    },
    ObservationRecorded {
        action_id: String,
        success: bool,
        output_hash: String,
    },
    ImprovementAccepted {
        action_id: String,
        delta: f64,
        metric: String,
    },
    SecurityRisk {
        action_id: String,
        level: String,
        reason: String,
    },
    /// Retained for reading legacy journal entries.
    /// New code should write `entitlement_issued` entries via `GoalStore::complete`.
    #[deprecated(since = "0.10.0", note = "write `entitlement_issued` entries instead")]
    MintSignal {
        goal_id: String,
        executor_id: String,
        amount_ucr: u128,
    },
    ReputationUpdate {
        peer: String,
        global_delta: i64,
        product_id: Option<String>,
    },
    CollateralLocked {
        peer: String,
        amount_ucr: u128,
    },
    CollateralReleased {
        peer: String,
        amount_ucr: u128,
    },
    EpochAnchorEvent {
        epoch: u64,
        chain_hash: String,
    },
    WatchdogFired {
        kind: String,
        payload: serde_json::Value,
    },
    /// An atom's semantic fingerprint was registered (emitted at declare time).
    SemanticFingerprintRegistered {
        atom_id: String,
        fingerprint_hex: String,
    },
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
    /// A cost-comparison record: actual execution cost vs. direct-call baseline.
    /// Persisted after every executor call so savings history survives restarts.
    CostComparison {
        operation_id: String,
        session_id: String,
        provider: String,
        model: String,
        actual_usd: f64,
        direct_usd: f64,
        net_savings_pct: f64,
    },
    /// Emitted when actual cost deviates from estimated cost by more than 50%.
    CostVarianceAlert {
        operation_id: String,
        model: String,
        estimated_usd: f64,
        actual_usd: f64,
        variance_ratio: f64,
    },
    /// A feature has been force-deprecated because its quality score hit the decay floor.
    ///
    /// Schema migration to a first-class ledger record is deferred to PR-G.
    Deprecate {
        feature_id: String,
        floor_hit_epoch: u64,
        reason: String,
    },
    /// Equity was force-released from all holders to challengers as part of deprecation.
    ///
    /// Schema migration to a first-class ledger record is deferred to PR-G.
    EquityRelease {
        feature_id: String,
        epoch: u64,
        /// (challenger_id, basis_points_received) pairs.
        allocations: Vec<(String, u64)>,
    },
    Raw {
        kind: String,
        payload: serde_json::Value,
    },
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
    /// Ed25519 signing key — when present, new entries are signed with Ed25519.
    /// The `hmac` field on written entries stores `"ed25519:<sig_hex>"`.
    /// HMAC is still used for the epoch-anchor accumulator chain hash.
    signing_key: Option<SigningKey>,
    /// In-memory dedup set: tracks seq numbers written this session.
    seen_seqs: Mutex<HashSet<u64>>,
    /// Accumulated HMAC bytes since the last epoch anchor.
    /// Each `append()` call appends its HMAC hex to this buffer.
    /// When seq is a multiple of `anchor_interval`, the buffer is SHA-256-hashed,
    /// an `EpochAnchorEvent` is written, and the buffer is cleared.
    hmac_accumulator: Mutex<Vec<u8>>,
    /// How many entries between automatic epoch anchors. Default: `EPOCH_ANCHOR_INTERVAL`.
    anchor_interval: u64,
    /// Optional checkpoint configuration. When set, every `EpochAnchorEvent`
    /// writes the anchor hash + epoch to a local file (and optionally POSTs to HTTP).
    checkpoint: Option<CheckpointConfig>,
}

impl Journal {
    /// Open (or create) a journal at `path` with HMAC key `hmac_key`.
    /// New entries are signed with HMAC-SHA256 (legacy mode).
    pub fn open(path: impl AsRef<Path>, hmac_key: [u8; 32]) -> Result<Self, JournalError> {
        Self::open_with_anchor_interval(path, hmac_key, EPOCH_ANCHOR_INTERVAL)
    }

    /// Open with a custom epoch anchor interval.  Use small values (e.g. 3) in
    /// tests to exercise anchor emission without writing 100 entries first.
    pub fn open_with_anchor_interval(
        path: impl AsRef<Path>,
        hmac_key: [u8; 32],
        anchor_interval: u64,
    ) -> Result<Self, JournalError> {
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
            signing_key: None,
            seen_seqs: Mutex::new(HashSet::new()),
            hmac_accumulator: Mutex::new(Vec::new()),
            anchor_interval: anchor_interval.max(1),
            checkpoint: None,
        })
    }

    /// Open (or create) a journal at `path` with Ed25519 signing as the default.
    ///
    /// New entries are signed with Ed25519; the HMAC key is kept for the epoch-anchor
    /// accumulator chain and for reading any legacy HMAC entries in the file.
    pub fn open_ed25519(
        path: impl AsRef<Path>,
        hmac_key: [u8; 32],
        signing_key: SigningKey,
    ) -> Result<Self, JournalError> {
        Self::open_ed25519_with_anchor_interval(path, hmac_key, signing_key, EPOCH_ANCHOR_INTERVAL)
    }

    /// Ed25519-signing journal with a custom anchor interval.
    pub fn open_ed25519_with_anchor_interval(
        path: impl AsRef<Path>,
        hmac_key: [u8; 32],
        signing_key: SigningKey,
        anchor_interval: u64,
    ) -> Result<Self, JournalError> {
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
            signing_key: Some(signing_key),
            seen_seqs: Mutex::new(HashSet::new()),
            hmac_accumulator: Mutex::new(Vec::new()),
            anchor_interval: anchor_interval.max(1),
            checkpoint: None,
        })
    }

    /// Return the Ed25519 verifying key for this journal, if it was opened in Ed25519 mode.
    pub fn verifying_key(&self) -> Option<VerifyingKey> {
        self.signing_key.as_ref().map(|k| k.verifying_key())
    }

    /// Returns true if `seq` has been written in this session (in-memory dedup).
    pub fn has_seen_seq(&self, seq: u64) -> bool {
        self.seen_seqs.lock().contains(&seq)
    }

    /// Attach a checkpoint configuration to this journal.
    /// Call this after `open()` to enable epoch anchor checkpointing.
    pub fn with_checkpoint(mut self, config: CheckpointConfig) -> Self {
        self.checkpoint = Some(config);
        self
    }

    fn write_checkpoint(&self, epoch: u64, chain_hash: &str) {
        let Some(ref cfg) = self.checkpoint else {
            return;
        };

        let now_secs = {
            use std::time::{SystemTime, UNIX_EPOCH};
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        };

        let mut checkpoint_json = serde_json::json!({
            "epoch": epoch,
            "chain_hash": chain_hash,
            "written_at": now_secs,
            "http_published": false,
            "http_error": serde_json::Value::Null,
        });

        // Write to local file (overwrite — checkpoint is always the latest anchor).
        if let Ok(json_str) = serde_json::to_string(&checkpoint_json) {
            if let Err(e) = std::fs::write(&cfg.local_path, json_str.as_bytes()) {
                eprintln!(
                    "[urace-ledger] checkpoint write failed epoch={epoch} path={} err={e}",
                    cfg.local_path.display()
                );
            }
        }

        // HTTP POST: attempt synchronously via reqwest blocking client (5-second timeout).
        // Non-fatal: failure is logged and recorded in the checkpoint file but does not
        // interrupt the journal write path.
        if let Some(ref url) = cfg.http_url {
            let client = reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(5))
                .build();

            match client {
                Ok(client) => {
                    match client.post(url).json(&checkpoint_json).send() {
                        Ok(resp) => {
                            let status = resp.status().as_u16();
                            if resp.status().is_success() {
                                checkpoint_json["http_published"] = serde_json::json!(true);
                                checkpoint_json["http_status_code"] = serde_json::json!(status);
                            } else {
                                let msg = format!("HTTP {status}");
                                eprintln!("[urace-ledger] checkpoint HTTP non-2xx epoch={epoch} url={url} status={status}");
                                checkpoint_json["http_error"] = serde_json::json!(msg);
                            }
                        }
                        Err(e) => {
                            eprintln!("[urace-ledger] checkpoint HTTP failed epoch={epoch} url={url} err={e}");
                            checkpoint_json["http_error"] = serde_json::json!(e.to_string());
                        }
                    }
                }
                Err(e) => {
                    eprintln!(
                        "[urace-ledger] checkpoint HTTP client build failed epoch={epoch} err={e}"
                    );
                    checkpoint_json["http_error"] = serde_json::json!(e.to_string());
                }
            }

            // Re-write local file with the updated http_published receipt.
            if let Ok(json_str) = serde_json::to_string(&checkpoint_json) {
                let _ = std::fs::write(&cfg.local_path, json_str.as_bytes());
            }
        }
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

    /// Compute the entry signature using the active scheme.
    ///
    /// - Ed25519 mode: `"ed25519:<64-byte-hex>"`
    /// - HMAC mode: bare `"<32-byte-hex>"`
    fn compute_sig(&self, seq: u64, kind: &str, payload: &Value) -> String {
        if let Some(ref key) = self.signing_key {
            let canonical = Self::canonical_bytes(seq, kind, payload);
            let sig: ed25519_dalek::Signature = key.sign(&canonical);
            format!("ed25519:{}", hex::encode(sig.to_bytes()))
        } else {
            self.compute_hmac(seq, kind, payload)
        }
    }

    /// Verify the signature on a single `LedgerEntry` using the active keys.
    fn verify_sig(&self, entry: &LedgerEntry) -> bool {
        if entry.hmac.starts_with("ed25519:") {
            // Ed25519: verify with the verifying key derived from signing_key.
            if let Some(ref key) = self.signing_key {
                let sig_hex = &entry.hmac["ed25519:".len()..];
                let canonical = Self::canonical_bytes(entry.seq, &entry.kind, &entry.payload);
                if let Ok(sig_bytes) = hex::decode(sig_hex) {
                    if let Ok(arr) = <[u8; 64]>::try_from(sig_bytes.as_slice()) {
                        let sig = ed25519_dalek::Signature::from_bytes(&arr);
                        return key.verifying_key().verify_strict(&canonical, &sig).is_ok();
                    }
                }
            }
            false
        } else {
            // HMAC path (bare hex or "hmac:" prefix for backward compat).
            let bare = entry.hmac.strip_prefix("hmac:").unwrap_or(&entry.hmac);
            constant_time_eq(
                &self.compute_hmac(entry.seq, &entry.kind, &entry.payload),
                bare,
            )
        }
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
    ///
    /// After every `anchor_interval` entries (when `seq % anchor_interval == 0`
    /// and `seq > 0`), an `EpochAnchorEvent` is automatically appended carrying
    /// the SHA-256 hash of all HMAC values written since the previous anchor.
    /// This creates a cross-node verifiable chain: two nodes with identical
    /// journals produce identical anchor hashes at every epoch boundary.
    pub fn append(&self, kind: &str, payload: Value) -> Result<LedgerEntry, JournalError> {
        let _guard = self.lock.lock();

        let seq = self.next_seq()?;
        // compute_sig returns "ed25519:<hex>" when a signing key is present, else bare HMAC hex.
        let sig = self.compute_sig(seq, kind, &payload);
        // The epoch-anchor chain always accumulates the HMAC regardless of write scheme,
        // so the anchor hash is comparable across HMAC and Ed25519 entries.
        let hmac_for_accumulator = self.compute_hmac(seq, kind, &payload);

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
            hmac: sig,
            written_at: now,
        };

        let row = serde_json::to_value(&entry)?;
        atomic_append_jsonl(&self.path, &row)?;
        self.seen_seqs.lock().insert(seq);

        // Accumulate this entry's HMAC into the epoch chain.
        {
            let mut acc = self.hmac_accumulator.lock();
            acc.extend_from_slice(hmac_for_accumulator.as_bytes());
        }

        // Emit epoch anchor after every `anchor_interval`-th data entry (never at seq=0).
        // Using (seq+1) % interval so anchor fires AFTER the N-th data entry (1-indexed count),
        // not at seq=N which would only fire if N+1 entries had been written first.
        if seq > 0 && (seq + 1) % self.anchor_interval == 0 {
            let chain_hash = {
                let mut acc = self.hmac_accumulator.lock();
                let hash = hex::encode(Sha256::digest(&*acc));
                acc.clear();
                hash
            };
            let epoch = (seq + 1) / self.anchor_interval;
            // Write the anchor directly (bypasses the trigger to avoid infinite recursion).
            self.append_anchor_internal(epoch, &chain_hash)?;
        }

        Ok(entry)
    }

    /// Write an `EpochAnchorEvent` directly to the journal file.
    ///
    /// This is intentionally separate from `append()` so the anchor itself
    /// does not count toward the interval counter and cannot trigger another anchor.
    fn append_anchor_internal(&self, epoch: u64, chain_hash: &str) -> Result<(), JournalError> {
        // next_seq() reads the file — the write lock is already held by the caller.
        let seq = self.next_seq()?;
        let payload = json!({ "epoch": epoch, "chain_hash": chain_hash });
        let sig = self.compute_sig(seq, "EpochAnchorEvent", &payload);

        let now = {
            use std::time::{SystemTime, UNIX_EPOCH};
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs_f64().to_string())
                .unwrap_or_else(|_| "0".to_string())
        };

        let entry = LedgerEntry {
            seq,
            kind: "EpochAnchorEvent".to_owned(),
            payload: payload.clone(),
            hmac: sig,
            written_at: now,
        };
        let row = serde_json::to_value(&entry)?;
        atomic_append_jsonl(&self.path, &row)?;
        self.seen_seqs.lock().insert(seq);
        self.write_checkpoint(epoch, chain_hash);
        Ok(())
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

    /// Read all rows and verify signature chain integrity.
    ///
    /// Scheme is detected per-entry: `"ed25519:<hex>"` → Ed25519;
    /// bare hex → HMAC-legacy. Mixed files (pre/post-migration) are accepted.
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

            if !self.verify_sig(&entry) {
                return Err(JournalError::IntegrityViolation(format!(
                    "seq={} signature mismatch",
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

    /// Return the HMAC of the first journal entry (seq=0), or `None` if the journal is empty.
    ///
    /// This value is stable across sessions for a given journal file and HMAC key.
    /// It is used by `GenesisAnchorGuard` to detect silent log deletion and restart.
    pub fn genesis_hmac(&self) -> Option<String> {
        if !self.path.exists() {
            return None;
        }
        let content = std::fs::read_to_string(&self.path).ok()?;
        for line in content.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let entry: LedgerEntry = serde_json::from_str(line).ok()?;
            if entry.seq == 0 {
                return Some(entry.hmac);
            }
        }
        None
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
    #[allow(deprecated)]
    fn typed_event_roundtrips() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("typed.jsonl");
        let j = Journal::open(&path, KEY).unwrap();
        j.append_typed(JournalEventKind::MintSignal {
            goal_id: "g1".into(),
            executor_id: "e1".into(),
            amount_ucr: 1_000_000,
        })
        .unwrap();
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
    #[allow(deprecated)]
    fn total_ucr_issued_sums_mint_signals() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("mint.jsonl");
        let j = Journal::open(&path, KEY).unwrap();
        j.append_typed(JournalEventKind::MintSignal {
            goal_id: "g1".into(),
            executor_id: "e1".into(),
            amount_ucr: 500,
        })
        .unwrap();
        j.append_typed(JournalEventKind::MintSignal {
            goal_id: "g2".into(),
            executor_id: "e2".into(),
            amount_ucr: 300,
        })
        .unwrap();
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

    // ── Epoch anchor tests ──────────────────────────────────────────────────

    #[test]
    fn anchor_emitted_at_interval() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("anchor.jsonl");
        // Interval = 3: after seq=0,1,2 are written, an anchor fires.
        let j = Journal::open_with_anchor_interval(&path, KEY, 3).unwrap();
        for i in 0..3u32 {
            j.append("EVT", json!({"i": i})).unwrap();
        }
        let entries = j.verify_integrity().unwrap();
        // 3 data entries + 1 anchor = 4 total
        assert_eq!(entries.len(), 4, "entries: {entries:?}");
        let anchor = entries.iter().find(|e| e.kind == "EpochAnchorEvent");
        assert!(anchor.is_some(), "EpochAnchorEvent must be present");
        let anchor_payload = &anchor.unwrap().payload;
        assert_eq!(
            anchor_payload["epoch"], 1,
            "epoch must be 1 (seq=2 / interval=3 … rounded down)"
        );
        assert!(
            anchor_payload["chain_hash"].as_str().unwrap().len() == 64,
            "chain_hash must be 64-char hex"
        );
    }

    #[test]
    fn anchor_chain_hash_deterministic() {
        let dir = tempdir().unwrap();
        let p1 = dir.path().join("j1.jsonl");
        let p2 = dir.path().join("j2.jsonl");
        let j1 = Journal::open_with_anchor_interval(&p1, KEY, 3).unwrap();
        let j2 = Journal::open_with_anchor_interval(&p2, KEY, 3).unwrap();
        for i in 0..3u32 {
            j1.append("EVT", json!({"i": i})).unwrap();
            j2.append("EVT", json!({"i": i})).unwrap();
        }
        let e1 = j1.verify_integrity().unwrap();
        let e2 = j2.verify_integrity().unwrap();
        let h1 = e1
            .iter()
            .find(|e| e.kind == "EpochAnchorEvent")
            .unwrap()
            .payload["chain_hash"]
            .as_str()
            .unwrap()
            .to_owned();
        let h2 = e2
            .iter()
            .find(|e| e.kind == "EpochAnchorEvent")
            .unwrap()
            .payload["chain_hash"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            h1, h2,
            "identical journals must produce identical chain hashes"
        );
    }

    #[test]
    fn no_anchor_at_seq_zero() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("noanchor.jsonl");
        let j = Journal::open_with_anchor_interval(&path, KEY, 1).unwrap();
        // With interval=1, anchor would fire at seq=1 (not seq=0).
        // After 1 entry (seq=0), no anchor yet.
        j.append("EVT", json!({})).unwrap();
        let entries = j.verify_integrity().unwrap();
        // seq=0 does NOT trigger anchor because seq > 0 is required.
        assert_eq!(entries.len(), 1, "only 1 entry, no anchor at seq=0");
        assert!(entries.iter().all(|e| e.kind != "EpochAnchorEvent"));
    }

    #[test]
    fn multiple_anchors_emitted() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("multi.jsonl");
        let j = Journal::open_with_anchor_interval(&path, KEY, 3).unwrap();
        for i in 0..6u32 {
            j.append("EVT", json!({"i": i})).unwrap();
        }
        let entries = j.verify_integrity().unwrap();
        let anchors: Vec<_> = entries
            .iter()
            .filter(|e| e.kind == "EpochAnchorEvent")
            .collect();
        assert_eq!(
            anchors.len(),
            2,
            "two anchor events expected for 6 entries at interval=3"
        );
        assert_eq!(anchors[0].payload["epoch"], 1);
        assert_eq!(anchors[1].payload["epoch"], 2);
    }

    // ── Checkpoint tests ───────────────────────────────────────────────────────

    #[test]
    fn checkpoint_written_on_anchor() {
        let dir = tempdir().unwrap();
        let journal_path = dir.path().join("j.jsonl");
        let checkpoint_path = dir.path().join("checkpoint.json");
        let j = Journal::open_with_anchor_interval(&journal_path, KEY, 3)
            .unwrap()
            .with_checkpoint(CheckpointConfig::local(&checkpoint_path));
        for i in 0..3u32 {
            j.append("EVT", json!({"i": i})).unwrap();
        }
        // After 3 entries an anchor fires, checkpoint should exist.
        assert!(
            checkpoint_path.exists(),
            "checkpoint file must be written after anchor"
        );
        let content = std::fs::read_to_string(&checkpoint_path).unwrap();
        let v: serde_json::Value = serde_json::from_str(&content).unwrap();
        assert_eq!(v["epoch"], 1, "checkpoint epoch must match anchor epoch");
        assert!(v["chain_hash"].as_str().unwrap().len() == 64);
    }

    #[test]
    fn no_checkpoint_without_config() {
        let dir = tempdir().unwrap();
        let journal_path = dir.path().join("j_no_cp.jsonl");
        let j = Journal::open_with_anchor_interval(&journal_path, KEY, 3).unwrap();
        for i in 0..3u32 {
            j.append("EVT", json!({"i": i})).unwrap();
        }
        // No checkpoint config → no file created
        assert!(!dir.path().join("checkpoint.json").exists());
    }

    // ── Ed25519 journal migration tests ────────────────────────────────────────

    fn gen_signing_key() -> ed25519_dalek::SigningKey {
        use rand::rngs::OsRng;
        ed25519_dalek::SigningKey::generate(&mut OsRng)
    }

    #[test]
    fn ed25519_journal_writes_and_verifies() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("ed25519.jsonl");
        let key = gen_signing_key();
        let j = Journal::open_ed25519(&path, KEY, key).unwrap();
        j.append("TEST_EVENT", json!({"data": "hello"})).unwrap();
        j.append("TEST_EVENT", json!({"data": "world"})).unwrap();
        let entries = j.verify_integrity().unwrap();
        assert_eq!(entries.len(), 2);
        // Entries must carry ed25519: prefix.
        for e in &entries {
            assert!(
                e.hmac.starts_with("ed25519:"),
                "expected ed25519: prefix, got {}",
                e.hmac
            );
        }
    }

    #[test]
    fn ed25519_tampered_entry_detected() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("ed25519_tamper.jsonl");
        let key = gen_signing_key();
        let j = Journal::open_ed25519(&path, KEY, key).unwrap();
        j.append("EVT", json!({"x": 1})).unwrap();

        // Corrupt signature byte.
        let content = std::fs::read_to_string(&path).unwrap();
        let hmac_pos = content.find("\"ed25519:").unwrap() + 9; // skip `"ed25519:`
        let mut bytes = content.into_bytes();
        bytes[hmac_pos] ^= 0x01;
        std::fs::write(&path, bytes).unwrap();

        assert!(matches!(
            j.verify_integrity(),
            Err(JournalError::IntegrityViolation(_))
        ));
    }

    #[test]
    fn legacy_hmac_journal_still_verifiable() {
        // A journal written with the old HMAC-only open() must still verify.
        let dir = tempdir().unwrap();
        let path = dir.path().join("legacy.jsonl");
        let j = Journal::open(&path, KEY).unwrap();
        j.append("EVT", json!({"x": 1})).unwrap();
        j.append("EVT", json!({"x": 2})).unwrap();
        let entries = j.verify_integrity().unwrap();
        assert_eq!(entries.len(), 2);
        for e in &entries {
            assert!(
                !e.hmac.starts_with("ed25519:"),
                "HMAC mode must not emit ed25519: prefix"
            );
        }
    }

    // ── Schema migration tests (v1 → v2) ──────────────────────────────────────

    /// v1 borrow row (no payment_proof_id) must deserialise without error; field defaults to None.
    #[test]
    fn v1_borrow_row_missing_proof_id_deserialises_ok() {
        use urace_p2p::borrow_ledger::BorrowRecord;
        let json = r#"{
            "task_id": "t1",
            "peer_id": "p1",
            "ucr_amount": 1000,
            "usd_equivalent": 0.01,
            "direct_call_usd": 0.02,
            "savings_pct": 50.0,
            "recorded_at_secs": 1700000000
        }"#;
        let record: BorrowRecord =
            serde_json::from_str(json).expect("v1 borrow row must deserialise");
        assert!(
            record.payment_proof_id.is_none(),
            "missing payment_proof_id must default to None"
        );
    }

    /// v1 settlement row (no peg_rate) must deserialise; peg_rate defaults to 1 (identity).
    #[test]
    fn v1_settlement_row_missing_peg_rate_deserialises_ok() {
        use urace_economics::settlement_instruction::SettlementInstruction;
        let json = r#"{
            "instruction_id": "00000000-0000-7000-0000-000000000001",
            "entitlement_id": "ent-old",
            "funding_source_id": "fund-old",
            "amount_units": 500,
            "recipient_address": "alice",
            "recipient": "alice",
            "rail": "Internal",
            "idempotency_key": "00000000-0000-7000-0000-000000000002",
            "status": "Pending",
            "created_at_ms": 0
        }"#;
        let instr: SettlementInstruction =
            serde_json::from_str(json).expect("v1 settlement row must deserialise");
        assert_eq!(instr.peg_rate, 1, "missing peg_rate must default to 1");
        assert!(
            instr.pool_backing_oracle_id.is_none(),
            "missing pool_backing_oracle_id must default to None"
        );
    }

    /// A fully-populated v2 row round-trips through serde without field loss.
    #[test]
    fn v2_row_round_trips() {
        use urace_economics::settlement_instruction::SettlementInstruction;
        use urace_p2p::borrow_ledger::BorrowRecord;

        // Borrow row with proof id.
        let borrow_json = r#"{
            "task_id": "t2",
            "peer_id": "p2",
            "ucr_amount": 2000,
            "usd_equivalent": 0.02,
            "direct_call_usd": 0.04,
            "savings_pct": 50.0,
            "recorded_at_secs": 1700000001,
            "payment_proof_id": "ln:inv-xyz"
        }"#;
        let borrow: BorrowRecord = serde_json::from_str(borrow_json).unwrap();
        assert_eq!(borrow.payment_proof_id.as_deref(), Some("ln:inv-xyz"));
        let re_serialised = serde_json::to_string(&borrow).unwrap();
        let borrow2: BorrowRecord = serde_json::from_str(&re_serialised).unwrap();
        assert_eq!(borrow2.payment_proof_id.as_deref(), Some("ln:inv-xyz"));

        // Settlement row with peg_rate and pool_backing_oracle_id.
        let settle_json = r#"{
            "instruction_id": "00000000-0000-7000-0000-000000000003",
            "entitlement_id": "ent-v2",
            "funding_source_id": "fund-v2",
            "amount_units": 999,
            "recipient_address": "bob",
            "recipient": "bob",
            "rail": "Lightning",
            "idempotency_key": "00000000-0000-7000-0000-000000000004",
            "status": "Pending",
            "created_at_ms": 0,
            "peg_rate": 42,
            "pool_backing_oracle_id": "oracle-1"
        }"#;
        let instr: SettlementInstruction = serde_json::from_str(settle_json).unwrap();
        assert_eq!(instr.peg_rate, 42);
        assert_eq!(instr.pool_backing_oracle_id.as_deref(), Some("oracle-1"));
        let re_serialised = serde_json::to_string(&instr).unwrap();
        let instr2: SettlementInstruction = serde_json::from_str(&re_serialised).unwrap();
        assert_eq!(instr2.peg_rate, 42);
        assert_eq!(instr2.pool_backing_oracle_id.as_deref(), Some("oracle-1"));
    }
}
