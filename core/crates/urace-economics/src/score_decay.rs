//! Epoch-based score decay.
//!
//! Scores decay exponentially over time so stale features lose competitive
//! ground against active newcomers.  The decay formula is:
//!
//!   `decayed = max(floor, score × (1 − rate)^epochs)`

/// Configuration for the exponential score decay model.
#[derive(Debug, Clone)]
pub struct ScoreDecayConfig {
    /// Fraction of the score lost per epoch (e.g. `0.02` = 2 % per epoch).
    pub decay_rate_per_epoch: f64,
    /// Minimum score after decay — the score never falls below this value.
    pub floor: f64,
}

impl Default for ScoreDecayConfig {
    fn default() -> Self {
        Self {
            decay_rate_per_epoch: 0.02,
            floor: 0.0,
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
        };
        // 1.0 × 0.5^100 is essentially 0.0, which is > -1.0, so result ≈ 0.0.
        let decayed = apply_decay(1.0, 100, &config);
        assert!(decayed >= config.floor);
    }
}
