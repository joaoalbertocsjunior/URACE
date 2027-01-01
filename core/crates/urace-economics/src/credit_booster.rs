//! F5 — Bounded within-rail credit-booster semantics.
//!
//! Inside a single rail, consumption rep translates into a multiplicative
//! booster on credit allocation / priority. The booster is bounded so a
//! whale with runaway rep cannot squeeze out everyone else:
//!
//! - Diminishing returns: booster grows as `1 + k · rep^exponent` with
//!   `exponent ∈ (0, 1]` (default 0.5 — square-root curve).
//! - Hard ceiling: result is clamped to `max_multiplier` (default 2.0).
//!
//! The booster is scope-local by construction: it consumes rep from the
//! same rail it modifies. F4 enforces the cross-rail isolation; this
//! module decides the within-rail magnitude.

use serde::{Deserialize, Serialize};

/// Booster-curve configuration. Defaults give a sqrt curve capped at 2×.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoosterConfig {
    pub scale: f64,
    pub exponent: f64,
    pub max_multiplier: f64,
}

impl Default for BoosterConfig {
    fn default() -> Self {
        Self {
            scale: 0.5,
            exponent: 0.5,
            max_multiplier: 2.0,
        }
    }
}

/// Compute the credit booster for `rep ≥ 0`.
///
/// Formula: `min(max_multiplier, 1 + scale · rep^exponent)`.
/// Returns `1.0` (no boost) for zero / negative rep.
#[must_use]
pub fn compute_booster(rep: f64, cfg: &BoosterConfig) -> f64 {
    if !rep.is_finite() || rep <= 0.0 {
        return 1.0;
    }
    let curve = 1.0 + cfg.scale * rep.powf(cfg.exponent);
    curve.min(cfg.max_multiplier).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> BoosterConfig {
        BoosterConfig::default()
    }

    #[test]
    fn f5_zero_rep_no_boost() {
        assert!((compute_booster(0.0, &cfg()) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn f5_negative_rep_no_boost() {
        assert!((compute_booster(-1.0, &cfg()) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn f5_nan_rep_no_boost() {
        assert_eq!(compute_booster(f64::NAN, &cfg()), 1.0);
    }

    #[test]
    fn f5_bounded_by_max_multiplier() {
        // Huge rep must still clamp at max_multiplier.
        let b = compute_booster(1e18, &cfg());
        assert!((b - cfg().max_multiplier).abs() < 1e-9);
    }

    #[test]
    fn f5_small_rep_gives_small_boost() {
        // 1.0 rep → 1 + 0.5 * 1^0.5 = 1.5
        let b = compute_booster(1.0, &cfg());
        assert!((b - 1.5).abs() < 1e-9);
    }

    #[test]
    fn f5_diminishing_returns() {
        // Doubling rep grows booster by less than double once past the floor.
        let a = compute_booster(1.0, &cfg()) - 1.0;
        let b = compute_booster(2.0, &cfg()) - 1.0;
        assert!(b < 2.0 * a);
    }

    #[test]
    fn f5_custom_config_respected() {
        let c = BoosterConfig {
            scale: 1.0,
            exponent: 1.0,
            max_multiplier: 5.0,
        };
        // 3.0 rep → 1 + 1 * 3 = 4, below max 5.
        assert!((compute_booster(3.0, &c) - 4.0).abs() < 1e-9);
        // 100 rep → 1 + 100 = 101, clamped at 5.
        assert!((compute_booster(100.0, &c) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn f5_monotonic_in_rep() {
        let b1 = compute_booster(1.0, &cfg());
        let b2 = compute_booster(2.0, &cfg());
        let b3 = compute_booster(4.0, &cfg());
        assert!(b1 <= b2 && b2 <= b3);
    }
}
