//! DAG-aware peer reputation scoring.
//!
//! Combines contribution depth (how many published features depend on a peer's
//! crate) with time-decayed reliability (successful vs. total uses) into a
//! single composite score used by the mint gate and borrow-price engine.

use std::collections::HashMap;

/// Rolling window for reliability tracking (90 days).
pub const RELIABILITY_WINDOW_SECS: u64 = 90 * 86_400;

/// Age threshold for the exponential decay half-point (45 days).
/// Events older than this are weighted at 0.5×; recent events at 1.0×.
pub const DECAY_THRESHOLD_SECS: u64 = 45 * 86_400;

// ---------------------------------------------------------------------------
// PeerContributionIndex
// ---------------------------------------------------------------------------

/// Tracks how many published features include a given peer's crate as a
/// dependency. Higher counts indicate broader influence in the DAG.
#[derive(Debug, Default, Clone)]
pub struct PeerContributionIndex {
    counts: HashMap<String, u64>,
}

impl PeerContributionIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Increment the feature-dependency count for `peer_id` by one.
    pub fn increment(&mut self, peer_id: &str) {
        *self.counts.entry(peer_id.to_owned()).or_insert(0) += 1;
    }

    /// Return the current feature-dependency count for `peer_id`.
    pub fn count(&self, peer_id: &str) -> u64 {
        self.counts.get(peer_id).copied().unwrap_or(0)
    }
}

// ---------------------------------------------------------------------------
// ReliabilityRecord
// ---------------------------------------------------------------------------

/// Single use event in the rolling window.
#[derive(Debug, Clone)]
struct UseEvent {
    timestamp_secs: u64,
    success: bool,
}

/// Per-peer reliability tracker using a rolling 90-day window with
/// exponential time-decay weighting.
#[derive(Debug, Default, Clone)]
pub struct ReliabilityRecord {
    events: HashMap<String, Vec<UseEvent>>,
}

impl ReliabilityRecord {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a use event for `peer_id` at `timestamp_secs`.
    pub fn record_use(&mut self, peer_id: &str, success: bool, timestamp_secs: u64) {
        self.events
            .entry(peer_id.to_owned())
            .or_default()
            .push(UseEvent {
                timestamp_secs,
                success,
            });
    }

    /// Compute the reliability score for `peer_id` as of `now_secs`.
    ///
    /// Events outside the 90-day rolling window are excluded. Within the
    /// window, events older than `DECAY_THRESHOLD_SECS` (45 days) are
    /// weighted at 0.5× and recent events at 1.0× before computing the
    /// weighted success ratio. Returns 1.0 if no data is available.
    pub fn reliability_score(&self, peer_id: &str, now_secs: u64) -> f64 {
        let Some(events) = self.events.get(peer_id) else {
            return 1.0;
        };

        let cutoff = now_secs.saturating_sub(RELIABILITY_WINDOW_SECS);
        let decay_boundary = now_secs.saturating_sub(DECAY_THRESHOLD_SECS);

        let mut weighted_success = 0.0_f64;
        let mut weighted_total = 0.0_f64;

        for ev in events {
            if ev.timestamp_secs < cutoff {
                continue;
            }
            // Events older than the decay threshold receive half weight.
            let weight = if ev.timestamp_secs < decay_boundary {
                0.5
            } else {
                1.0
            };
            weighted_total += weight;
            if ev.success {
                weighted_success += weight;
            }
        }

        if weighted_total == 0.0 {
            1.0
        } else {
            weighted_success / weighted_total
        }
    }
}

// ---------------------------------------------------------------------------
// Composite score
// ---------------------------------------------------------------------------

/// Compute a composite DAG reputation score for `peer_id`.
///
/// `score = 0.4 × normalized_contribution + 0.6 × reliability_score`
///
/// Contribution is normalized via a sigmoid-like function:
/// `normalized = contribution / (contribution + 100.0)` so that 100 features ≈ 0.5.
pub fn peer_reputation_score(
    peer_id: &str,
    contribution_index: &PeerContributionIndex,
    reliability: &ReliabilityRecord,
    now_secs: u64,
) -> f64 {
    let contribution = contribution_index.count(peer_id) as f64;
    let normalized_contribution = contribution / (contribution + 100.0);
    let rel = reliability.reliability_score(peer_id, now_secs);
    0.4 * normalized_contribution + 0.6 * rel
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_of_peer_with_zero_uses_is_one() {
        let idx = PeerContributionIndex::new();
        let rel = ReliabilityRecord::new();
        // reliability_score returns 1.0 when no data; contribution = 0
        // score = 0.4 * (0/(0+100)) + 0.6 * 1.0 = 0.0 + 0.6 = 0.6
        let score = peer_reputation_score("unknown", &idx, &rel, 1_000_000);
        assert!((score - 0.6).abs() < 1e-9, "expected 0.6, got {score}");
    }

    #[test]
    fn score_drops_with_failures() {
        let idx = PeerContributionIndex::new();
        let mut rel = ReliabilityRecord::new();
        let now = 1_000_000u64;
        // Record 1 success and 3 failures — reliability = 0.25
        rel.record_use("peer-x", true, now - 100);
        rel.record_use("peer-x", false, now - 90);
        rel.record_use("peer-x", false, now - 80);
        rel.record_use("peer-x", false, now - 70);
        let score = peer_reputation_score("peer-x", &idx, &rel, now);
        // 0.4 * 0.0 + 0.6 * 0.25 = 0.15
        assert!((score - 0.15).abs() < 1e-9, "expected 0.15, got {score}");
    }

    #[test]
    fn decay_reduces_weight_of_old_events() {
        let _idx = PeerContributionIndex::new();
        let mut rel = ReliabilityRecord::new();
        // Use a now far enough in the future to avoid overflow (> 90 days)
        let now = RELIABILITY_WINDOW_SECS + 1_000_000u64;
        // 1 old failure (> 45 days ago, weight 0.5) and 1 recent success (weight 1.0)
        let old_ts = now - DECAY_THRESHOLD_SECS - 100; // just over threshold, still within 90-day window
        let new_ts = now - 100; // recent
        rel.record_use("peer-d", false, old_ts);
        rel.record_use("peer-d", true, new_ts);
        // weighted_success = 1.0, weighted_total = 1.5 → reliability = 1.0/1.5 ≈ 0.6667
        let rel_score = rel.reliability_score("peer-d", now);
        assert!(
            (rel_score - (1.0 / 1.5)).abs() < 1e-6,
            "expected ~0.667, got {rel_score}"
        );
    }

    #[test]
    fn contribution_raises_score() {
        let mut idx = PeerContributionIndex::new();
        let rel = ReliabilityRecord::new();
        let now = 1_000_000u64;
        // 100 feature dependencies → normalized = 100/200 = 0.5
        for _ in 0..100 {
            idx.increment("peer-c");
        }
        let score = peer_reputation_score("peer-c", &idx, &rel, now);
        // 0.4 * 0.5 + 0.6 * 1.0 = 0.2 + 0.6 = 0.8
        assert!((score - 0.8).abs() < 1e-9, "expected 0.8, got {score}");
    }

    #[test]
    fn events_outside_window_excluded() {
        let _idx = PeerContributionIndex::new();
        let mut rel = ReliabilityRecord::new();
        // Use a now far enough in the future to avoid overflow
        let now = RELIABILITY_WINDOW_SECS + 1_000_000u64;
        // Record a failure outside the 90-day window — should be ignored
        let old = now - RELIABILITY_WINDOW_SECS - 1;
        rel.record_use("peer-e", false, old);
        let score = rel.reliability_score("peer-e", now);
        assert!(
            (score - 1.0).abs() < 1e-9,
            "out-of-window failure must not reduce score"
        );
    }
}
