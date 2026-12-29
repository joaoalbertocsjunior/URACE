//! Proactive token budget tracker — prevents dispatch when quota is exhausted.
//!
//! Backed by a JSONL append log so usage survives process restarts.
//! `remaining_budget()` is called before every AIAgent/LLMApi dispatch to avoid
//! reactive 429 errors that waste a full round-trip.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A single token-usage record appended to the JSONL log.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenUsageRecord {
    /// ISO-8601 timestamp.
    pub at: String,
    /// Tokens consumed in this call.
    pub tokens_used: u64,
    /// Goal or task that triggered the call, for attribution.
    pub goal_id: Option<String>,
    /// Executor class (e.g. "AIAgent", "LLMApi").
    pub executor_class: Option<String>,
}

/// JSONL-backed tracker that checks budget before dispatch.
pub struct TokenBudgetTracker {
    jsonl_path: PathBuf,
    /// Maximum tokens allowed in the rolling 24-hour window.
    pub daily_limit: u64,
}

impl TokenBudgetTracker {
    pub fn new(jsonl_path: impl Into<PathBuf>, daily_limit: u64) -> Self {
        Self {
            jsonl_path: jsonl_path.into(),
            daily_limit,
        }
    }

    pub fn for_state_dir(state_dir: &Path, daily_limit: u64) -> Self {
        Self::new(state_dir.join("token_budget.jsonl"), daily_limit)
    }

    /// Tokens consumed in the last 24 hours from the JSONL log.
    pub fn used_in_last_24h(&self) -> u64 {
        let Ok(raw) = std::fs::read_to_string(&self.jsonl_path) else {
            return 0;
        };
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let cutoff = now_secs.saturating_sub(86400);
        raw.lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|v| {
                v.get("at")
                    .and_then(|t| t.as_str())
                    .and_then(|t| parse_unix_secs(t))
                    .map(|ts| ts >= cutoff)
                    .unwrap_or(false)
            })
            .filter_map(|v| v.get("tokens_used").and_then(|n| n.as_u64()))
            .sum()
    }

    /// Remaining budget tokens. 0 means exhausted.
    pub fn remaining_budget(&self) -> u64 {
        self.daily_limit.saturating_sub(self.used_in_last_24h())
    }

    /// Whether dispatch should proceed.
    pub fn has_budget(&self) -> bool {
        self.remaining_budget() > 0
    }

    /// Append a usage record. Called after each successful dispatch.
    pub fn record_usage(
        &self,
        tokens_used: u64,
        goal_id: Option<&str>,
        executor_class: Option<&str>,
    ) {
        let record = TokenUsageRecord {
            at: now_iso(),
            tokens_used,
            goal_id: goal_id.map(|s| s.to_owned()),
            executor_class: executor_class.map(|s| s.to_owned()),
        };
        if let Ok(line) = serde_json::to_string(&record) {
            if let Some(parent) = self.jsonl_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            use std::io::Write as _;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.jsonl_path)
            {
                let _ = writeln!(f, "{line}");
            }
        }
    }
}

fn now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("{secs}")
}

fn parse_unix_secs(s: &str) -> Option<u64> {
    s.parse::<u64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn token_budget_starts_at_full_when_no_log() {
        let dir = TempDir::new().unwrap();
        let tracker = TokenBudgetTracker::for_state_dir(dir.path(), 100_000);
        assert_eq!(tracker.remaining_budget(), 100_000);
        assert!(tracker.has_budget());
    }

    #[test]
    fn token_budget_decrements_after_record_usage() {
        let dir = TempDir::new().unwrap();
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).unwrap();
        let tracker = TokenBudgetTracker::for_state_dir(&state_dir, 50_000);
        tracker.record_usage(10_000, Some("goal-1"), Some("AIAgent"));
        assert_eq!(tracker.used_in_last_24h(), 10_000);
        assert_eq!(tracker.remaining_budget(), 40_000);
    }

    #[test]
    fn token_budget_exhausted_returns_zero_remaining() {
        let dir = TempDir::new().unwrap();
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).unwrap();
        let tracker = TokenBudgetTracker::for_state_dir(&state_dir, 5_000);
        tracker.record_usage(5_000, None, None);
        assert_eq!(tracker.remaining_budget(), 0);
        assert!(!tracker.has_budget());
    }

    #[test]
    fn token_budget_missing_file_returns_full_budget() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("nonexistent.jsonl");
        let tracker = TokenBudgetTracker::new(path, 200_000);
        assert_eq!(tracker.remaining_budget(), 200_000);
    }
}
