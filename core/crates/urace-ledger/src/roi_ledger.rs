//! ROI ledger — append-only record of value delivered per accepted contribution.
//!
//! Each entry tracks: contribution_id, goal_id, execution_cost_usd, quality_delta,
//! kpi_improvements, and timestamp. `total_roi()` computes sum(quality_delta ×
//! value_weight) / total_cost_usd for the full ledger.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// One ROI record per accepted contribution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoiEntry {
    pub contribution_id: String,
    pub goal_id: String,
    pub execution_cost_usd: f64,
    pub quality_delta: f64,
    pub kpi_improvement: HashMap<String, f64>,
    pub timestamp_secs: u64,
}

impl RoiEntry {
    pub fn new(
        contribution_id: impl Into<String>,
        goal_id: impl Into<String>,
        execution_cost_usd: f64,
        quality_delta: f64,
    ) -> Self {
        RoiEntry {
            contribution_id: contribution_id.into(),
            goal_id: goal_id.into(),
            execution_cost_usd,
            quality_delta,
            kpi_improvement: HashMap::new(),
            timestamp_secs: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        }
    }

    pub fn with_kpi(mut self, metric: impl Into<String>, delta: f64) -> Self {
        self.kpi_improvement.insert(metric.into(), delta);
        self
    }
}

/// Append-only ROI ledger backed by a JSONL file.
///
/// Each `record_contribution()` call appends a line.
/// `total_roi()` replays the file and computes the aggregate.
pub struct RoiLedger {
    path: PathBuf,
    /// value_weight maps quality_delta to monetary value (default: 100 USD per point).
    value_weight: f64,
}

impl RoiLedger {
    /// Open or create the ROI ledger at `path`.
    pub fn open(path: impl AsRef<Path>) -> Self {
        RoiLedger {
            path: path.as_ref().to_owned(),
            value_weight: 100.0,
        }
    }

    pub fn with_value_weight(mut self, weight: f64) -> Self {
        self.value_weight = weight;
        self
    }

    /// Append one ROI entry to the ledger.
    pub fn record_contribution(&self, entry: &RoiEntry) -> std::io::Result<()> {
        use std::io::Write;
        let line = serde_json::to_string(entry)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        writeln!(f, "{line}")
    }

    /// Read all entries from the ledger.
    pub fn entries(&self) -> Vec<RoiEntry> {
        let raw = match std::fs::read_to_string(&self.path) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        raw.lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    /// Compute total ROI as sum(quality_delta × value_weight) / total_cost_usd.
    ///
    /// Returns `None` when total cost is zero (undefined).
    pub fn total_roi(&self) -> Option<f64> {
        let entries = self.entries();
        if entries.is_empty() {
            return None;
        }
        let total_value: f64 = entries
            .iter()
            .map(|e| e.quality_delta * self.value_weight)
            .sum();
        let total_cost: f64 = entries.iter().map(|e| e.execution_cost_usd).sum();
        if total_cost == 0.0 {
            None
        } else {
            Some(total_value / total_cost)
        }
    }

    /// Count of contributions recorded.
    pub fn contribution_count(&self) -> usize {
        self.entries().len()
    }
}
