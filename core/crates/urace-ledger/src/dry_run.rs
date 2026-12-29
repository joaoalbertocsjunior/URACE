//! L3 — Dry-run accrual ledger.
//! Captures would-be mint events without touching the real TokenLedger.
//! Mint gate (score_delta > 0) still applies — a failing-gate claim is never recorded.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// A single would-be mint event that passed all gates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DryRunWrite {
    /// Unix epoch seconds.
    pub ts: String,
    pub claim_id: String,
    pub would_mint_units: u64,
    pub score_delta: f32,
    /// Gate label → decision string.
    pub gate_breakdown: BTreeMap<String, String>,
}

impl DryRunWrite {
    pub fn new(claim_id: impl Into<String>, would_mint_units: u64, score_delta: f32) -> Self {
        let ts = {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            format!("{now}")
        };
        Self {
            ts,
            claim_id: claim_id.into(),
            would_mint_units,
            score_delta,
            gate_breakdown: BTreeMap::new(),
        }
    }

    pub fn with_gate(mut self, gate: impl Into<String>, decision: impl Into<String>) -> Self {
        self.gate_breakdown.insert(gate.into(), decision.into());
        self
    }
}

/// In-memory dry-run ledger. Thread-safe via parking_lot::Mutex.
pub struct DryRunLedger {
    writes: Mutex<Vec<DryRunWrite>>,
}

impl DryRunLedger {
    pub fn new() -> Self {
        Self {
            writes: Mutex::new(Vec::new()),
        }
    }

    /// Record a would-be mint. Only call when score_delta > 0 and all gates pass.
    pub fn record(&self, w: DryRunWrite) {
        self.writes.lock().push(w);
    }

    /// Drain all recorded writes (clears the buffer).
    pub fn drain(&self) -> Vec<DryRunWrite> {
        std::mem::take(&mut *self.writes.lock())
    }

    /// Non-destructive snapshot.
    pub fn snapshot(&self) -> Vec<DryRunWrite> {
        self.writes.lock().clone()
    }

    /// Export all writes as JSONL to `path`.
    pub fn export_jsonl(&self, path: &Path) -> anyhow::Result<()> {
        let writes = self.writes.lock();
        let mut lines = String::new();
        for w in writes.iter() {
            lines.push_str(&serde_json::to_string(w)?);
            lines.push('\n');
        }
        std::fs::write(path, lines)?;
        Ok(())
    }
}

impl Default for DryRunLedger {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn dry_run_diverts_mints() {
        let ledger = DryRunLedger::new();
        ledger.record(DryRunWrite::new("claim-1", 1_000_000, 0.5));
        ledger.record(DryRunWrite::new("claim-2", 2_000_000, 0.8));
        let writes = ledger.snapshot();
        assert_eq!(writes.len(), 2);
        assert_eq!(writes[0].claim_id, "claim-1");
        assert_eq!(writes[1].would_mint_units, 2_000_000);
    }

    #[test]
    fn jsonl_export_round_trips() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("dry_run.jsonl");
        let ledger = DryRunLedger::new();
        ledger.record(DryRunWrite::new("c1", 500, 0.3).with_gate("coverage", "pass"));
        ledger.export_jsonl(&path).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        let parsed: DryRunWrite = serde_json::from_str(content.trim()).unwrap();
        assert_eq!(parsed.claim_id, "c1");
        assert_eq!(parsed.gate_breakdown["coverage"], "pass");
    }

    #[test]
    fn drain_clears_buffer() {
        let ledger = DryRunLedger::new();
        ledger.record(DryRunWrite::new("x", 1, 0.1));
        let drained = ledger.drain();
        assert_eq!(drained.len(), 1);
        assert_eq!(ledger.snapshot().len(), 0);
    }
}
