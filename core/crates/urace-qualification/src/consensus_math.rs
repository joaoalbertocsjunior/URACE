//! Consensus mathematics — Bittensor Yuma adaptation for URACE.
//!
//! Provides credibility-weighted median (outlier-resistant aggregation) and
//! EMA bond update (per-pair trust tracking) for `DistributedEvaluator` and
//! `PlannerModel`.
//!
//! All functions operate on f64 scores normalised to [0.0, 1.0].
//! The weighted-median algorithm is O(n log n) via sort + prefix-sum pivot.

/// Compute the credibility-weighted median of `scores` using `weights`.
///
/// `scores` and `weights` must have equal length; weights need not sum to 1.0.
/// Returns 0.0 for empty inputs.
///
/// Algorithm: sort (score, weight) pairs by score, walk the sorted list
/// accumulating weight until we cross the 50th percentile of total weight.
pub fn credibility_weighted_median(scores: &[f64], weights: &[f64]) -> f64 {
    assert_eq!(
        scores.len(),
        weights.len(),
        "scores and weights must have equal length"
    );
    if scores.is_empty() {
        return 0.0;
    }
    if scores.len() == 1 {
        return scores[0];
    }

    // Build (score, weight) pairs and sort by score ascending.
    let mut pairs: Vec<(f64, f64)> = scores
        .iter()
        .zip(weights.iter())
        .map(|(&s, &w)| (s, w.max(0.0))) // clamp negative weights to 0
        .collect();
    pairs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let total_weight: f64 = pairs.iter().map(|(_, w)| w).sum();
    if total_weight <= 0.0 {
        // All weights zero — return simple mean.
        return scores.iter().sum::<f64>() / scores.len() as f64;
    }

    let half = total_weight / 2.0;
    let mut accumulated = 0.0;
    for (score, weight) in &pairs {
        accumulated += weight;
        if accumulated >= half {
            return *score;
        }
    }
    // Fallback: return last score.
    pairs.last().map(|(s, _)| *s).unwrap_or(0.0)
}

/// Per-element EMA bond update — Bittensor `mat_ema_alpha` adaptation.
///
/// `result = alpha * new_obs + (1 - alpha) * current`, clamped to [0.0, 1.0].
/// `alpha` must be in (0.0, 1.0]; values outside this range are clamped.
pub fn ema_bond_update(current: f64, new_obs: f64, alpha: f64) -> f64 {
    let alpha = alpha.clamp(1e-9, 1.0);
    let result = alpha * new_obs + (1.0 - alpha) * current;
    result.clamp(0.0, 1.0)
}

/// Safe sigmoid — clamps input to [-20.0, 20.0] before computing.
///
/// `sigmoid(x) = 1 / (1 + exp(-(rho * (x - kappa))))`.
/// Input clamping prevents overflow for extreme values (Bittensor pattern).
pub fn sigmoid_safe(x: f64, rho: f64, kappa: f64) -> f64 {
    let z = (rho * (x - kappa)).clamp(-20.0, 20.0);
    1.0 / (1.0 + (-z).exp())
}

/// Uniform credibility weights — all peers weighted equally (1.0).
///
/// Convenience for callers that don't yet track per-peer accuracy.
pub fn uniform_weights(n: usize) -> Vec<f64> {
    vec![1.0; n]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weighted_median_equal_weights_is_simple_median() {
        // Scores: [0.2, 0.5, 0.8] with equal weights → median = 0.5
        let scores = [0.2, 0.5, 0.8];
        let weights = [1.0, 1.0, 1.0];
        let result = credibility_weighted_median(&scores, &weights);
        assert!((result - 0.5).abs() < 1e-10, "expected 0.5, got {result}");
    }

    #[test]
    fn weighted_median_outlier_clipped_by_low_weight() {
        // Outlier 0.99 has negligible weight; bulk of weight on scores near 0.5.
        let scores = [0.5, 0.5, 0.5, 0.99];
        let weights = [3.0, 3.0, 3.0, 0.01];
        let result = credibility_weighted_median(&scores, &weights);
        assert!(
            (result - 0.5).abs() < 1e-10,
            "outlier should be clipped, got {result}"
        );
    }

    #[test]
    fn weighted_median_majority_case() {
        // 4 approvers at 0.9 vs 1 rejector at 0.1, equal weights → median = 0.9
        let scores = [0.1, 0.9, 0.9, 0.9, 0.9];
        let weights = uniform_weights(5);
        let result = credibility_weighted_median(&scores, &weights);
        assert!((result - 0.9).abs() < 1e-10, "got {result}");
    }

    #[test]
    fn weighted_median_single_element() {
        assert!((credibility_weighted_median(&[0.7], &[1.0]) - 0.7).abs() < 1e-10);
    }

    #[test]
    fn weighted_median_empty() {
        assert_eq!(credibility_weighted_median(&[], &[]), 0.0);
    }

    #[test]
    fn ema_bond_converges_to_new_value() {
        // After many updates with new_obs = 0.9 and alpha = 0.5, should converge to 0.9.
        let mut bond = 0.0_f64;
        for _ in 0..100 {
            bond = ema_bond_update(bond, 0.9, 0.5);
        }
        assert!((bond - 0.9).abs() < 0.01, "EMA should converge, got {bond}");
    }

    #[test]
    fn ema_bond_clamped_to_unit_interval() {
        let result = ema_bond_update(0.5, 2.0, 0.5); // new_obs out of range
        assert!(result <= 1.0, "must be clamped to 1.0, got {result}");
        let result2 = ema_bond_update(0.5, -1.0, 0.5);
        assert!(result2 >= 0.0, "must be clamped to 0.0, got {result2}");
    }

    #[test]
    fn sigmoid_safe_no_overflow() {
        // Should not panic or produce NaN/inf for extreme inputs.
        let result = sigmoid_safe(1e30, 1.0, 0.0);
        assert!(result.is_finite(), "must be finite");
        let result2 = sigmoid_safe(-1e30, 1.0, 0.0);
        assert!(result2.is_finite(), "must be finite");
    }

    #[test]
    fn sigmoid_safe_midpoint() {
        // At x=kappa, result = 0.5 regardless of rho.
        let result = sigmoid_safe(0.5, 10.0, 0.5);
        assert!((result - 0.5).abs() < 1e-10, "got {result}");
    }
}
