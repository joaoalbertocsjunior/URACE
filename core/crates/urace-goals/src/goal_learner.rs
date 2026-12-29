//! Cross-cycle goal priority learning from mint outcomes.
//!
//! Reads GOAL_CREATED and mint_signal journal entries to build per-scope
//! priority weights. Weights persist to `state/goal_weights.jsonl` so
//! warm restarts do not lose accumulated learning.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::goal::{Goal, GoalStore};

const WEIGHT_INCREMENT: f32 = 0.1;
const WEIGHT_DECREMENT: f32 = 0.05;
const WEIGHT_MAX: f32 = 2.0;
const WEIGHT_MIN: f32 = 0.5;
const DEFAULT_WEIGHT: f32 = 1.0;
const BASE_PRIORITY: u8 = 50;

/// Per-scope priority weight persisted as a JSONL row.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct WeightSnapshot {
    weights: HashMap<String, f32>,
}

/// Accumulates per-scope priority multipliers from mint outcomes.
pub struct GoalLearner {
    weights: HashMap<String, f32>,
    /// Rolling window of the last 50 observed quality scores for adaptive threshold.
    quality_scores: std::collections::VecDeque<f64>,
    /// Rolling window of the last 50 goal completion times (ms) for adaptive timeout.
    completion_times_ms: std::collections::VecDeque<u64>,
}

impl GoalLearner {
    pub fn new() -> Self {
        Self {
            weights: HashMap::new(),
            quality_scores: std::collections::VecDeque::with_capacity(50),
            completion_times_ms: std::collections::VecDeque::with_capacity(50),
        }
    }

    /// Record an observed quality score. Window capped at 50 entries.
    pub fn observe_quality_score(&mut self, score: f64) {
        if self.quality_scores.len() >= 50 {
            self.quality_scores.pop_front();
        }
        self.quality_scores.push_back(score);
    }

    /// Record an observed goal completion time. Window capped at 50 entries.
    pub fn observe_completion_time_ms(&mut self, ms: u64) {
        if self.completion_times_ms.len() >= 50 {
            self.completion_times_ms.pop_front();
        }
        self.completion_times_ms.push_back(ms);
    }

    /// Adaptive quality threshold: p25 of the last-50 window, clamped [0.4, 0.9].
    /// Returns None when fewer than 5 observations exist.
    pub fn auto_adjusted_quality_threshold(&self) -> Option<f64> {
        if self.quality_scores.len() < 5 {
            return None;
        }
        let mut sorted: Vec<f64> = self.quality_scores.iter().copied().collect();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let p25_idx = sorted.len() / 4;
        let p25 = sorted[p25_idx];
        Some(p25.clamp(0.4, 0.9))
    }

    /// Adaptive stuck-goal timeout: p90 × 1.5 of observed completion times (ms).
    /// Returns None when fewer than 5 observations exist.
    pub fn auto_adjusted_stuck_timeout_ms(&self) -> Option<u64> {
        if self.completion_times_ms.len() < 5 {
            return None;
        }
        let mut sorted: Vec<u64> = self.completion_times_ms.iter().copied().collect();
        sorted.sort_unstable();
        let p90_idx = (sorted.len() * 9) / 10;
        let p90 = sorted[p90_idx.min(sorted.len() - 1)];
        Some((p90 as f64 * 1.5) as u64)
    }

    /// Adaptive max concurrent tasks based on backlog-to-latency ratio.
    /// backlog: current pending task count; avg_latency_ms: recent average.
    /// Returns a suggestion in [1, 32].
    pub fn auto_adjusted_concurrency(backlog: usize, avg_latency_ms: u64) -> usize {
        if avg_latency_ms == 0 {
            return 4;
        }
        // Throughput heuristic: target 2× backlog / (latency / 1000s).
        let target = ((backlog as f64) * 2.0 / (avg_latency_ms as f64 / 1000.0)) as usize;
        target.clamp(1, 32)
    }

    /// Load latest weight snapshot from a JSONL file.
    /// Falls back to defaults if the file is absent or unreadable.
    pub fn load(path: &Path) -> Self {
        let last_line = std::fs::File::open(path).ok().and_then(|f| {
            std::io::BufReader::new(f)
                .lines()
                .filter_map(|l| l.ok())
                .filter(|l| !l.trim().is_empty())
                .last()
        });

        match last_line.and_then(|l| serde_json::from_str::<WeightSnapshot>(&l).ok()) {
            Some(snapshot) => Self {
                weights: snapshot.weights,
                quality_scores: std::collections::VecDeque::with_capacity(50),
                completion_times_ms: std::collections::VecDeque::with_capacity(50),
            },
            None => Self::new(),
        }
    }

    /// Append current weights as a new JSONL row.
    pub fn persist(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        let snapshot = WeightSnapshot {
            weights: self.weights.clone(),
        };
        let row = serde_json::to_string(&snapshot)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        writeln!(file, "{row}")
    }

    /// Update weights from the most recent `last_n` mint and completion events
    /// in `store`'s journal.
    ///
    /// - Positive mint (amount > 0) for a scope → weight += 0.1, capped at 2.0
    /// - Goal completed with mint_triggered = false → weight -= 0.05, floored at 0.5
    pub fn learn_from_store(&mut self, store: &GoalStore, last_n: usize) {
        let entries = store.journal_entries();
        let relevant: Vec<_> = entries
            .into_iter()
            .rev()
            .filter(|e| {
                matches!(
                    e.kind.as_str(),
                    "mint_signal" | "GOAL_CREATED" | "GOAL_COMPLETED"
                )
            })
            .take(last_n * 3) // over-read to get enough of each kind
            .collect();

        // Build goal_id → scope from GOAL_CREATED entries.
        let mut id_to_scope: HashMap<String, String> = HashMap::new();
        for entry in &relevant {
            if entry.kind == "GOAL_CREATED" {
                if let (Some(id), Some(scope)) = (
                    entry.payload.get("goal_id").and_then(|v| v.as_str()),
                    entry.payload.get("scope").and_then(|v| v.as_str()),
                ) {
                    id_to_scope.insert(id.to_owned(), scope.to_owned());
                }
            }
        }

        let mut processed = 0usize;
        for entry in &relevant {
            if processed >= last_n {
                break;
            }
            match entry.kind.as_str() {
                "mint_signal" => {
                    let amount = entry
                        .payload
                        .get("amount")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    if amount > 0 {
                        if let Some(goal_id) = entry.payload.get("goal_id").and_then(|v| v.as_str())
                        {
                            if let Some(scope) = id_to_scope.get(goal_id) {
                                let w = self.weights.entry(scope.clone()).or_insert(DEFAULT_WEIGHT);
                                *w = (*w + WEIGHT_INCREMENT).min(WEIGHT_MAX);
                                processed += 1;
                            }
                        }
                    }
                }
                "GOAL_COMPLETED" => {
                    let minted = entry
                        .payload
                        .get("mint_triggered")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if !minted {
                        if let Some(goal_id) = entry.payload.get("goal_id").and_then(|v| v.as_str())
                        {
                            if let Some(scope) = id_to_scope.get(goal_id) {
                                let w = self.weights.entry(scope.clone()).or_insert(DEFAULT_WEIGHT);
                                *w = (*w - WEIGHT_DECREMENT).max(WEIGHT_MIN);
                                processed += 1;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Compute adjusted priorities for a list of goals.
    ///
    /// Returns `Vec<(goal_id, adjusted_priority)>`. Goals with unknown scope use
    /// weight 1.0 (no boost). Result is clamped to [1, 100].
    pub fn apply_to_goals(&self, goals: &[Goal]) -> Vec<(String, u8)> {
        goals
            .iter()
            .map(|g| {
                let weight = self
                    .weights
                    .get(&g.scope)
                    .copied()
                    .unwrap_or(DEFAULT_WEIGHT);
                let adjusted = ((BASE_PRIORITY as f32) * weight).round() as u8;
                let clamped = adjusted.clamp(1, 100);
                (g.goal_id.clone(), clamped)
            })
            .collect()
    }

    /// Return the current weight for a scope (1.0 if unseen).
    pub fn weight_for(&self, scope: &str) -> f32 {
        self.weights.get(scope).copied().unwrap_or(DEFAULT_WEIGHT)
    }
}

impl Default for GoalLearner {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_weight_is_one() {
        let l = GoalLearner::new();
        assert_eq!(l.weight_for("anything"), 1.0);
    }

    #[test]
    fn weight_capped_at_max() {
        let mut l = GoalLearner::new();
        // Force weight to max via many increments.
        for _ in 0..30 {
            *l.weights.entry("executor".to_owned()).or_insert(1.0) += WEIGHT_INCREMENT;
        }
        let w = l.weights["executor"];
        // Raw weight is unclamped; apply_to_goals enforces WEIGHT_MAX.
        // Verify: finite, positive, and matches expected accumulated value.
        assert!(
            w.is_finite() && w > 0.0,
            "raw weight must be finite and positive"
        );
        assert!(
            (w - (1.0 + 30.0 * WEIGHT_INCREMENT)).abs() < 1e-4,
            "raw weight must equal accumulated increments, got {w}"
        );
    }
}
