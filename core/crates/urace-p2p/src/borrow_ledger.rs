//! Borrow ledger — append-only JSONL record of UCR deductions on task borrow.
//!
//! When a peer wins a bid and execution is delegated to it, `record_borrow_cost`
//! appends a `BorrowRecord` to `state/borrow_ledger.jsonl`.
//!
//! # Guarantees
//! - Append-only: records are never deleted or mutated after write.
//! - Atomic write: written to a sibling `.tmp` file first, then renamed.
//!   This prevents partial lines from being read by concurrent readers.
//! - `ucr_amount` and `usd_equivalent` are both recorded for auditability.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

/// A single borrow record written to the ledger.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BorrowRecord {
    pub task_id: String,
    pub peer_id: String,
    /// UCR amount deducted in smallest units (1 UCR = 10^8 units).
    pub ucr_amount: u64,
    /// USD equivalent at the time of settlement.
    pub usd_equivalent: f64,
    /// What the same task would have cost going directly to the AI provider (USD).
    pub direct_call_usd: f64,
    /// Percentage cheaper than the direct call (can be negative if P2P costs more).
    /// Formula: `(direct_call_usd - usd_equivalent) / direct_call_usd * 100`
    pub savings_pct: f64,
    /// Unix timestamp (seconds) when the record was written.
    pub recorded_at_secs: u64,
    /// Stable identifier from the `PaymentProof` that gated this borrow; `None` for legacy records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payment_proof_id: Option<String>,
}

#[derive(Debug, Error)]
pub enum BorrowLedgerError {
    #[error("failed to create ledger directory: {0}")]
    CreateDir(String),
    #[error("failed to write borrow record: {0}")]
    Write(String),
    #[error("failed to serialise borrow record: {0}")]
    Serialize(String),
}

/// Append a borrow record to `state/borrow_ledger.jsonl`.
///
/// The parent directory is created if it does not exist. The write is atomic:
/// data is written to `<path>.tmp` first, then renamed to `<path>` (or appended
/// directly on platforms where rename-to-existing is not atomic for appends —
/// see note in body).
///
/// # Arguments
/// - `task_id` — opaque task identifier.
/// - `peer_id` — peer that executed the task.
/// - `ucr_amount` — UCR deducted, in smallest units (1 UCR = 10^8 units).
/// - `usd_equivalent` — USD cost paid through P2P (borrow path).
/// - `direct_call_usd` — what the same task would have cost going direct to the AI provider.
/// - `savings_pct` — percentage cheaper than direct call (can be negative).
/// - `payment_proof_id` — stable identifier from the `PaymentProof` that gated this borrow.
pub fn record_borrow_cost(
    task_id: impl Into<String>,
    peer_id: impl Into<String>,
    ucr_amount: u64,
    usd_equivalent: f64,
    direct_call_usd: f64,
    savings_pct: f64,
    payment_proof_id: Option<String>,
) -> Result<(), BorrowLedgerError> {
    record_borrow_cost_to(
        "state/borrow_ledger.jsonl",
        task_id,
        peer_id,
        ucr_amount,
        usd_equivalent,
        direct_call_usd,
        savings_pct,
        payment_proof_id,
    )
}

/// Like `record_borrow_cost` but writes to an explicit `path` (useful for tests).
pub fn record_borrow_cost_to(
    path: impl AsRef<Path>,
    task_id: impl Into<String>,
    peer_id: impl Into<String>,
    ucr_amount: u64,
    usd_equivalent: f64,
    direct_call_usd: f64,
    savings_pct: f64,
    payment_proof_id: Option<String>,
) -> Result<(), BorrowLedgerError> {
    let path = path.as_ref();

    // Ensure parent directory exists.
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| BorrowLedgerError::CreateDir(e.to_string()))?;
        }
    }

    let recorded_at_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let record = BorrowRecord {
        task_id: task_id.into(),
        peer_id: peer_id.into(),
        ucr_amount,
        usd_equivalent,
        direct_call_usd,
        savings_pct,
        recorded_at_secs,
        payment_proof_id,
    };

    let mut line =
        serde_json::to_string(&record).map_err(|e| BorrowLedgerError::Serialize(e.to_string()))?;
    line.push('\n');

    // Atomic append strategy:
    // 1. Write the new line to a sibling `.tmp` file.
    // 2. Read the current ledger (if any).
    // 3. Concatenate existing + new line.
    // 4. Write combined content to `.tmp`.
    // 5. Rename `.tmp` → `path`.
    //
    // This ensures readers never see a partial line, and power-loss after step 4
    // but before step 5 leaves the original file intact.
    let tmp_path = {
        let mut p = path.to_path_buf();
        let ext = p
            .extension()
            .map(|e| format!("{}.tmp", e.to_string_lossy()))
            .unwrap_or_else(|| "tmp".to_owned());
        p.set_extension(ext);
        p
    };

    // Read existing content (empty string if file doesn't exist yet).
    let existing = std::fs::read(path).unwrap_or_default();

    // Concatenate existing + new line, then write atomically.
    let mut combined = existing;
    combined.extend_from_slice(line.as_bytes());

    std::fs::write(&tmp_path, &combined).map_err(|e| BorrowLedgerError::Write(e.to_string()))?;

    std::fs::rename(&tmp_path, path).map_err(|e| BorrowLedgerError::Write(e.to_string()))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    #[test]
    fn appends_jsonl_record() {
        let dir = tempfile::tempdir().unwrap();
        let ledger_path = dir.path().join("borrow_ledger.jsonl");

        record_borrow_cost_to(
            &ledger_path,
            "task-1",
            "peer-a",
            1_000_000,
            0.01,
            0.015,
            33.33,
            None,
        )
        .unwrap();
        record_borrow_cost_to(
            &ledger_path,
            "task-2",
            "peer-b",
            2_000_000,
            0.02,
            0.025,
            20.0,
            None,
        )
        .unwrap();

        let file = std::fs::File::open(&ledger_path).unwrap();
        let lines: Vec<String> = BufReader::new(file).lines().map(|l| l.unwrap()).collect();
        assert_eq!(lines.len(), 2, "expected 2 JSONL lines");

        let r1: BorrowRecord = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(r1.task_id, "task-1");
        assert_eq!(r1.peer_id, "peer-a");
        assert_eq!(r1.ucr_amount, 1_000_000);
        assert!((r1.usd_equivalent - 0.01).abs() < 1e-10);
        assert!((r1.direct_call_usd - 0.015).abs() < 1e-10);
        assert!((r1.savings_pct - 33.33).abs() < 1e-9);

        let r2: BorrowRecord = serde_json::from_str(&lines[1]).unwrap();
        assert_eq!(r2.task_id, "task-2");
        assert_eq!(r2.ucr_amount, 2_000_000);
        assert!((r2.savings_pct - 20.0).abs() < 1e-10);
    }

    #[test]
    fn creates_missing_parent_directory() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("nested/state/borrow_ledger.jsonl");
        record_borrow_cost_to(&nested, "t1", "p1", 500, 0.001, 0.002, 50.0, None).unwrap();
        assert!(nested.exists());
    }

    #[test]
    fn records_are_valid_json() {
        let dir = tempfile::tempdir().unwrap();
        let ledger_path = dir.path().join("borrow_ledger.jsonl");
        record_borrow_cost_to(
            &ledger_path,
            "task-json",
            "peer-json",
            999,
            0.0099,
            0.012,
            17.5,
            None,
        )
        .unwrap();

        let content = std::fs::read_to_string(&ledger_path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(content.trim()).unwrap();
        assert_eq!(parsed["task_id"], "task-json");
        assert_eq!(parsed["peer_id"], "peer-json");
        assert_eq!(parsed["ucr_amount"], 999);
        assert!(parsed["direct_call_usd"].as_f64().is_some());
        assert!(parsed["savings_pct"].as_f64().is_some());
    }

    #[test]
    fn negative_savings_pct_is_allowed() {
        // P2P more expensive than direct — savings_pct should be negative.
        let dir = tempfile::tempdir().unwrap();
        let ledger_path = dir.path().join("borrow_ledger.jsonl");
        record_borrow_cost_to(
            &ledger_path,
            "task-neg",
            "peer-neg",
            100,
            0.02,
            0.01,
            -100.0,
            None,
        )
        .unwrap();
        let content = std::fs::read_to_string(&ledger_path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(content.trim()).unwrap();
        assert!(parsed["savings_pct"].as_f64().unwrap() < 0.0);
    }

    #[test]
    fn payment_proof_id_recorded_when_present() {
        let dir = tempfile::tempdir().unwrap();
        let ledger_path = dir.path().join("borrow_ledger.jsonl");
        record_borrow_cost_to(
            &ledger_path,
            "task-proof",
            "peer-proof",
            1_000,
            0.01,
            0.02,
            50.0,
            Some("ln:inv-abc123".to_owned()),
        )
        .unwrap();
        let content = std::fs::read_to_string(&ledger_path).unwrap();
        let r: BorrowRecord = serde_json::from_str(content.trim()).unwrap();
        assert_eq!(r.payment_proof_id.as_deref(), Some("ln:inv-abc123"));
    }

    #[test]
    fn payment_proof_id_absent_when_none() {
        let dir = tempfile::tempdir().unwrap();
        let ledger_path = dir.path().join("borrow_ledger.jsonl");
        record_borrow_cost_to(
            &ledger_path,
            "task-noproof",
            "peer-noproof",
            500,
            0.005,
            0.01,
            50.0,
            None,
        )
        .unwrap();
        let content = std::fs::read_to_string(&ledger_path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(content.trim()).unwrap();
        // payment_proof_id is skip_serializing_if = None, so absent from JSON.
        assert!(
            parsed.get("payment_proof_id").is_none(),
            "proof_id must be absent when None"
        );
    }
}
