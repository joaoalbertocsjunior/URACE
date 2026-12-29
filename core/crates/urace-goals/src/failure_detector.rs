//! Per-scope consecutive failure counting with meta-goal escalation.
//!
//! When a scope fails `threshold` times in a row, `record_failure` returns a
//! `GoalSuggestion` that callers should pass to `AutoGoalEngine::suggest_from_outcomes`.
//! The count is reset after escalation to avoid duplicate meta-goals.

use crate::outcome_miner::GoalSuggestion;
use dashmap::DashMap;

/// Default consecutive-failure threshold before a debug goal is created.
pub const DEFAULT_THRESHOLD: u32 = 3;

/// Tracks consecutive failures per scope and escalates at threshold.
pub struct FailurePatternDetector {
    counts: DashMap<String, u32>,
    threshold: u32,
}

impl FailurePatternDetector {
    pub fn new() -> Self {
        Self {
            counts: DashMap::new(),
            threshold: DEFAULT_THRESHOLD,
        }
    }

    /// Override the consecutive-failure threshold.
    pub fn with_threshold(threshold: u32) -> Self {
        Self {
            counts: DashMap::new(),
            threshold,
        }
    }

    /// Record a failure for `scope`.
    ///
    /// Returns `Some(suggestion)` exactly once when the count reaches `threshold`,
    /// then resets the count so the meta-goal is not created again until the next
    /// run of `threshold` consecutive failures.
    pub fn record_failure(&self, scope: &str) -> Option<GoalSuggestion> {
        let mut count = self.counts.entry(scope.to_owned()).or_insert(0);
        *count += 1;
        if *count >= self.threshold {
            *count = 0;
            Some(GoalSuggestion {
                title: format!("Investigate repeated failures in scope: {scope}"),
                scope: scope.to_owned(),
            })
        } else {
            None
        }
    }

    /// Record a success for `scope`, resetting its consecutive-failure count.
    pub fn record_success(&self, scope: &str) {
        self.counts.insert(scope.to_owned(), 0);
    }

    /// Current consecutive failure count for a scope (0 if never seen).
    #[cfg(test)]
    pub fn count_for(&self, scope: &str) -> u32 {
        self.counts.get(scope).map(|v| *v).unwrap_or(0)
    }
}

impl Default for FailurePatternDetector {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_suggestion_before_threshold() {
        let d = FailurePatternDetector::new();
        assert!(d.record_failure("executor").is_none());
        assert!(d.record_failure("executor").is_none());
    }

    #[test]
    fn suggestion_at_threshold() {
        let d = FailurePatternDetector::new();
        d.record_failure("executor");
        d.record_failure("executor");
        let result = d.record_failure("executor");
        assert!(result.is_some());
        let s = result.unwrap();
        assert!(s.title.contains("executor"));
        assert_eq!(s.scope, "executor");
    }

    #[test]
    fn count_resets_after_escalation() {
        let d = FailurePatternDetector::new();
        for _ in 0..3 {
            d.record_failure("executor");
        }
        // count is reset to 0; next 2 failures should not trigger
        assert!(d.record_failure("executor").is_none());
        assert!(d.record_failure("executor").is_none());
        assert_eq!(d.count_for("executor"), 2);
    }

    #[test]
    fn success_resets_count() {
        let d = FailurePatternDetector::new();
        d.record_failure("executor");
        d.record_failure("executor");
        d.record_success("executor");
        assert_eq!(d.count_for("executor"), 0);
        // After reset, need threshold again
        assert!(d.record_failure("executor").is_none());
        assert!(d.record_failure("executor").is_none());
    }

    #[test]
    fn independent_scopes() {
        let d = FailurePatternDetector::new();
        d.record_failure("executor");
        d.record_failure("memory");
        d.record_failure("executor");
        d.record_failure("memory");
        // neither reached threshold yet
        assert_eq!(d.count_for("executor"), 2);
        assert_eq!(d.count_for("memory"), 2);
    }
}
