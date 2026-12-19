//! Epoch-based score decay.
//!
//! Scores decay exponentially over time so stale features lose competitive
//! ground against active newcomers.  The decay formula is:
//!
//!   `decayed = max(floor, score × (1 − rate)^epochs)`

use std::collections::HashMap;

/// Configuration for the exponential score decay model.
#[derive(Debug, Clone)]
pub struct ScoreDecayConfig {
    /// Fraction of the score lost per epoch (e.g. `0.02` = 2 % per epoch).
    pub decay_rate_per_epoch: f64,
    /// Minimum score after decay — the score never falls below this value.
    pub floor: f64,
    /// Score added per adoption event; resets the decay clock. Default `0.05`.
    pub adoption_boost: f64,
}

impl Default for ScoreDecayConfig {
    fn default() -> Self {
        Self {
            decay_rate_per_epoch: 0.02,
            floor: 0.0,
            adoption_boost: 0.05,
        }
    }
}

/// Apply exponential decay to `current_score` over `epochs_since_update` epochs.
///
/// Returns `max(floor, score × (1 − rate)^epochs)`.
/// Returns `current_score` unchanged when `epochs_since_update` is 0.
pub fn apply_decay(
    current_score: f64,
    epochs_since_update: u64,
    config: &ScoreDecayConfig,
) -> f64 {
    if epochs_since_update == 0 {
        return current_score;
    }
    let decay_factor = (1.0 - config.decay_rate_per_epoch).powi(epochs_since_update as i32);
    (current_score * decay_factor).max(config.floor)
}

// ── ScoreTracker ──────────────────────────────────────────────────────────────

/// Per-feature score tracker that regenerates score on adoption events.
///
/// Each adoption resets the decay clock and adds `adoption_boost`, preventing
/// active features from being displaced purely by elapsed time.
pub struct ScoreTracker {
    /// per-feature: (current_score, last_adopted_epoch)
    scores: HashMap<String, (f64, u64)>,
    config: ScoreDecayConfig,
}

impl ScoreTracker {
    pub fn new(config: ScoreDecayConfig) -> Self {
        Self {
            scores: HashMap::new(),
            config,
        }
    }

    /// Record a new adoption: resets decay clock, applies adoption_boost.
    pub fn record_adoption(&mut self, feature_id: &str, current_epoch: u64) {
        let entry = self
            .scores
            .entry(feature_id.to_string())
            .or_insert((0.0, current_epoch));
        // apply pending decay first
        let (score, last_epoch) = *entry;
        let decayed = apply_decay(score, current_epoch.saturating_sub(last_epoch), &self.config);
        // then add boost, cap at 1.0
        *entry = ((decayed + self.config.adoption_boost).min(1.0), current_epoch);
    }

    /// Current effective score accounting for decay since last adoption.
    pub fn effective_score(&self, feature_id: &str, current_epoch: u64) -> f64 {
        match self.scores.get(feature_id) {
            None => 0.0,
            Some(&(score, last_epoch)) => {
                apply_decay(score, current_epoch.saturating_sub(last_epoch), &self.config)
            }
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decay_reduces_score() {
        let config = ScoreDecayConfig::default(); // 2 % per epoch, floor 0.0
        let original = 1.0_f64;
        let decayed = apply_decay(original, 10, &config);
        // (1 - 0.02)^10 = 0.98^10 ≈ 0.8171 < 1.0
        assert!(decayed < original, "decayed ({decayed}) must be less than original ({original})");
        let expected = 0.98_f64.powi(10);
        assert!(
            (decayed - expected).abs() < 1e-10,
            "expected ≈ {expected}, got {decayed}"
        );
    }

    #[test]
    fn test_decay_clamps_to_floor() {
        let config = ScoreDecayConfig {
            decay_rate_per_epoch: 0.02,
            floor: 0.5,
            adoption_boost: 0.05,
        };
        // After many epochs the natural decay would go below 0.5; floor prevents it.
        let decayed = apply_decay(1.0, 1_000, &config);
        assert!(
            decayed >= config.floor,
            "decayed ({decayed}) must not go below floor ({})",
            config.floor
        );
        assert_eq!(decayed, config.floor);
    }

    #[test]
    fn test_zero_epochs_no_change() {
        let config = ScoreDecayConfig::default();
        let score = 0.75;
        assert_eq!(apply_decay(score, 0, &config), score);
    }

    #[test]
    fn test_decay_negative_floor_still_clamps() {
        let config = ScoreDecayConfig {
            decay_rate_per_epoch: 0.5,
            floor: -1.0,
            adoption_boost: 0.05,
        };
        // 1.0 × 0.5^100 is essentially 0.0, which is > -1.0, so result ≈ 0.0.
        let decayed = apply_decay(1.0, 100, &config);
        assert!(decayed >= config.floor);
    }

    // ── ScoreTracker ──────────────────────────────────────────────────────────

    #[test]
    fn test_adoption_resets_decay_clock() {
        let config = ScoreDecayConfig::default(); // 2% decay, boost 0.05
        let mut tracker = ScoreTracker::new(config.clone());

        // adopt at epoch 0, check score at epoch 10
        tracker.record_adoption("feat-a", 0);
        let with_adoption = tracker.effective_score("feat-a", 10);

        // without adoption: score starts at 0.0, stays 0.0
        let without_adoption = ScoreTracker::new(config).effective_score("feat-a", 10);

        assert!(
            with_adoption > without_adoption,
            "with_adoption ({with_adoption}) must exceed without_adoption ({without_adoption})"
        );
    }

    #[test]
    fn test_no_adoption_decays_to_floor() {
        let config = ScoreDecayConfig {
            decay_rate_per_epoch: 0.02,
            floor: 0.1,
            adoption_boost: 0.05,
        };
        let mut tracker = ScoreTracker::new(config.clone());

        // seed an initial score via one adoption at epoch 0
        tracker.record_adoption("feat-b", 0);

        // after 10_000 epochs with no further adoption, must be at floor
        let score = tracker.effective_score("feat-b", 10_000);
        assert!(
            (score - config.floor).abs() < 1e-10,
            "expected floor {}, got {score}",
            config.floor
        );
    }

    #[test]
    fn test_challenger_beats_decayed_incumbent() {
        let config = ScoreDecayConfig::default(); // 2% decay, boost 0.05
        let mut tracker = ScoreTracker::new(config);

        // incumbent adopted only at epoch 0
        tracker.record_adoption("incumbent", 0);
        // challenger adopted at epoch 50
        tracker.record_adoption("challenger", 50);

        // compare at epoch 60
        let incumbent = tracker.effective_score("incumbent", 60);
        let challenger = tracker.effective_score("challenger", 60);

        assert!(
            challenger > incumbent,
            "challenger ({challenger}) must beat decayed incumbent ({incumbent}) at epoch 60"
        );
    }
}
