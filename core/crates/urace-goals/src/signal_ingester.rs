//! Signal ingestion — routes externally observed metric signals to goal KPI updates.

use crate::goal::{GoalStatus, GoalStore};
use serde::{Deserialize, Serialize};

/// A single observed metric event from an external source.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductSignal {
    /// Metric name matching goal `kpi_target` metric label (e.g. `"test_pass_rate"`).
    pub metric_name: String,
    /// Observed value.
    pub value: f64,
    /// Human-readable source tag (e.g. `"ci_coverage"`, `"benchmark_runner"`).
    pub source: String,
    /// Unix timestamp of observation.
    pub observed_at_secs: u64,
}

impl ProductSignal {
    pub fn new(metric_name: impl Into<String>, value: f64, source: impl Into<String>) -> Self {
        ProductSignal {
            metric_name: metric_name.into(),
            value,
            source: source.into(),
            observed_at_secs: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        }
    }
}

/// Routes product signals to matching goals via KPI progress updates.
pub struct SignalIngester;

impl SignalIngester {
    /// Deliver `signal` to all goals whose `scope` matches `signal.metric_name`.
    ///
    /// For each matching goal that has a `kpi_target` set, calls
    /// `GoalStore::update_kpi_progress()`. Returns the count of goals updated
    /// (auto-completed goals are included in this count).
    pub fn ingest(signal: &ProductSignal, goal_store: &GoalStore) -> usize {
        let matching: Vec<String> = goal_store
            .goals_by_status(GoalStatus::Pending)
            .into_iter()
            .filter(|g| g.scope == signal.metric_name && g.kpi_target.is_some())
            .map(|g| g.goal_id)
            .collect();

        let mut updated = 0usize;
        for goal_id in matching {
            if goal_store
                .update_kpi_progress(&goal_id, signal.value)
                .is_ok()
            {
                updated += 1;
            }
        }
        updated
    }
}
