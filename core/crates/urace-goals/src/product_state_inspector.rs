//! Product state inspector — aggregates live goal, KPI, and ROI data into a snapshot.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use crate::goal::{GoalStatus, GoalStore};

/// Point-in-time snapshot of the product's operational state.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProductStateSnapshot {
    /// Number of goals currently in Pending or InProgress status.
    pub active_goals: usize,
    /// Number of goals that have reached Completed status.
    pub completed_goals: usize,
    /// Flat KPI metric map (ingested from attached sources).
    pub kpi_metrics: HashMap<String, f64>,
    /// Total ROI as sum(quality_delta × weight) / total_cost, or None when undefined.
    pub total_roi: Option<f64>,
    /// Total accepted contributions recorded in the ROI ledger.
    pub contribution_count: usize,
    /// Unix timestamp when this snapshot was taken.
    pub snapshot_at_secs: u64,
}

/// Derives a `ProductStateSnapshot` from live in-memory stores.
pub struct ProductStateInspector;

impl ProductStateInspector {
    /// Inspect current product state from the provided stores.
    ///
    /// `roi_path` is the path to the ROI JSONL ledger (may not exist yet).
    pub fn inspect(
        goal_store: &GoalStore,
        kpi_metrics: HashMap<String, f64>,
        roi_path: &Path,
    ) -> ProductStateSnapshot {
        let active_goals = goal_store.goals_by_status(GoalStatus::Pending).len();
        let completed_goals = goal_store.goals_by_status(GoalStatus::Completed).len();

        let (total_roi, contribution_count) = {
            let ledger = urace_ledger::RoiLedger::open(roi_path);
            (ledger.total_roi(), ledger.contribution_count())
        };

        let snapshot_at_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        ProductStateSnapshot {
            active_goals,
            completed_goals,
            kpi_metrics,
            total_roi,
            contribution_count,
            snapshot_at_secs,
        }
    }
}
