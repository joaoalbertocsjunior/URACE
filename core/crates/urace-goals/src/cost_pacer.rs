//! CostPacer — EMA-based cost-per-delta ratio self-regulator for the improvement loop.
//!
//! Tracks the rolling cost (in UCR base units) per score-delta unit earned.
//! When the EMA ratio exceeds `max_ratio_ucr_per_delta`, the pacer signals
//! "slow down" and the improvement loop should skip a cycle or reduce its
//! executor budget.
//!
//! # Formula
//! ```text
//! ema_new = alpha × (cost / delta) + (1 - alpha) × ema_old
//! ```
//! Where `alpha ∈ (0.0, 1.0]` controls responsiveness: higher alpha = faster adaptation.
//!
//! # Policy
//! - `should_throttle()` returns `true` when `ema_ratio > max_ratio_ucr_per_delta`.
//! - Zero or negative `delta` is ignored — cost is recorded but EMA is not updated.
//! - Pacer starts with `ema_ratio = 0.0` (no throttle at first cycle).

/// Default EMA smoothing factor.
pub const DEFAULT_ALPHA: f64 = 0.2;

/// Default maximum acceptable cost-per-delta ratio before throttling.
///
/// 1 UCR base unit of cost per 1 point of score delta is the default ceiling.
pub const DEFAULT_MAX_RATIO_UCR_PER_DELTA: f64 = 1.0;

/// EMA-based cost-per-delta pacer for the improvement loop.
pub struct CostPacer {
    /// EMA smoothing factor (0 < alpha ≤ 1).
    alpha: f64,
    /// Maximum acceptable EMA ratio before throttling.
    max_ratio: f64,
    /// Current EMA of cost-per-delta.
    pub ema_ratio: f64,
    /// Total cycles observed (including ignored zero-delta cycles).
    pub cycle_count: u64,
    /// Total UCR cost accumulated across all cycles.
    pub total_cost_ucr: u64,
}

impl CostPacer {
    pub fn new(alpha: f64, max_ratio_ucr_per_delta: f64) -> Self {
        CostPacer {
            alpha: alpha.clamp(1e-9, 1.0),
            max_ratio: max_ratio_ucr_per_delta,
            ema_ratio: 0.0,
            cycle_count: 0,
            total_cost_ucr: 0,
        }
    }

    /// Create a pacer with default parameters.
    pub fn default_pacer() -> Self {
        Self::new(DEFAULT_ALPHA, DEFAULT_MAX_RATIO_UCR_PER_DELTA)
    }

    /// Record a completed cycle.
    ///
    /// Updates the EMA if `score_delta > 0`. Zero or negative deltas are
    /// recorded in cost tracking but do not shift the EMA.
    pub fn record(&mut self, cost_ucr: u64, score_delta: f64) {
        self.cycle_count += 1;
        self.total_cost_ucr = self.total_cost_ucr.saturating_add(cost_ucr);

        if score_delta > 0.0 {
            let ratio = cost_ucr as f64 / score_delta;
            self.ema_ratio = self.alpha * ratio + (1.0 - self.alpha) * self.ema_ratio;
        }
    }

    /// True if the EMA ratio exceeds the maximum threshold (loop should throttle).
    pub fn should_throttle(&self) -> bool {
        self.ema_ratio > self.max_ratio
    }

    /// Suggested executor budget multiplier based on the EMA ratio.
    ///
    /// Returns a value in `[0.1, 1.0]`:
    /// - `1.0` when well below the max ratio (no throttle).
    /// - `0.1` when at or above 10× the max ratio (severe throttle).
    pub fn budget_multiplier(&self) -> f64 {
        if self.max_ratio <= 0.0 || self.ema_ratio <= 0.0 {
            return 1.0;
        }
        let overrun = self.ema_ratio / self.max_ratio;
        (1.0 / overrun).clamp(0.1, 1.0)
    }

    /// Reset the EMA to zero (use after a regime change, e.g. new goal or provider swap).
    pub fn reset(&mut self) {
        self.ema_ratio = 0.0;
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_throttle_at_start() {
        let pacer = CostPacer::default_pacer();
        assert!(!pacer.should_throttle());
        assert_eq!(pacer.budget_multiplier(), 1.0);
    }

    #[test]
    fn ema_updates_on_positive_delta() {
        let mut pacer = CostPacer::new(1.0, 1.0); // alpha=1.0 → EMA = last ratio
        pacer.record(100, 50.0); // ratio = 100/50 = 2.0
        assert!((pacer.ema_ratio - 2.0).abs() < 1e-9);
        assert!(
            pacer.should_throttle(),
            "ratio 2.0 > max 1.0 should throttle"
        );
    }

    #[test]
    fn zero_delta_does_not_update_ema() {
        let mut pacer = CostPacer::new(1.0, 1.0);
        pacer.record(1000, 0.0); // zero delta — EMA should remain 0
        assert_eq!(pacer.ema_ratio, 0.0);
        assert!(!pacer.should_throttle());
    }

    #[test]
    fn negative_delta_does_not_update_ema() {
        let mut pacer = CostPacer::new(1.0, 1.0);
        pacer.record(500, -1.0);
        assert_eq!(pacer.ema_ratio, 0.0);
    }

    #[test]
    fn ema_smoothing_with_alpha_0_2() {
        let mut pacer = CostPacer::new(0.2, 10.0);
        // After 1 cycle: ema = 0.2 × (10/1) + 0.8 × 0 = 2.0
        pacer.record(10, 1.0);
        assert!((pacer.ema_ratio - 2.0).abs() < 1e-9);
        // After 2nd cycle: ema = 0.2 × 10 + 0.8 × 2.0 = 2.0 + 1.6 = 3.6
        pacer.record(10, 1.0);
        assert!((pacer.ema_ratio - 3.6).abs() < 1e-9);
    }

    #[test]
    fn budget_multiplier_clamps_to_01_at_10x_overrun() {
        let mut pacer = CostPacer::new(1.0, 1.0);
        pacer.record(100, 1.0); // ratio = 100 → 100× overrun
        assert!((pacer.budget_multiplier() - 0.1).abs() < 1e-9);
    }

    #[test]
    fn budget_multiplier_1_when_below_max() {
        let mut pacer = CostPacer::new(1.0, 10.0);
        pacer.record(5, 1.0); // ratio = 5, max = 10 → multiplier = 10/5 = 2 → clamped to 1.0
        assert!((pacer.budget_multiplier() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn reset_clears_ema() {
        let mut pacer = CostPacer::new(1.0, 1.0);
        pacer.record(100, 1.0);
        assert!(pacer.ema_ratio > 0.0);
        pacer.reset();
        assert_eq!(pacer.ema_ratio, 0.0);
        assert!(!pacer.should_throttle());
    }

    #[test]
    fn total_cost_accumulates() {
        let mut pacer = CostPacer::default_pacer();
        pacer.record(100, 1.0);
        pacer.record(200, 2.0);
        assert_eq!(pacer.total_cost_ucr, 300);
        assert_eq!(pacer.cycle_count, 2);
    }
}
