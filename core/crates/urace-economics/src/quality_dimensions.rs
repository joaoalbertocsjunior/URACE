//! Multi-dimensional quality scoring for UCR mint eligibility.
//!
//! A single `score_delta` scalar is insufficient to capture the breadth of
//! quality signals URACE tracks.  `QualityDimensions` decomposes quality into
//! four orthogonal axes; `DimensionWeights` governs their relative importance.

use serde::{Deserialize, Serialize};

/// Per-dimension weights used when computing a composite quality score.
///
/// Weights must sum to 1.0 (tolerance 0.001).  The defaults reflect the
/// relative importance of each axis in the URACE acceptance policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DimensionWeights {
    pub correctness: f64,     // default 0.40
    pub security: f64,        // default 0.30
    pub performance: f64,     // default 0.15
    pub maintainability: f64, // default 0.15
}

impl Default for DimensionWeights {
    fn default() -> Self {
        Self {
            correctness: 0.40,
            security: 0.30,
            performance: 0.15,
            maintainability: 0.15,
        }
    }
}

impl DimensionWeights {
    /// Panics in debug if weights don't sum to ~1.0 (tolerance 0.001).
    pub fn validate(&self) {
        let sum = self.correctness + self.security + self.performance + self.maintainability;
        debug_assert!(
            (sum - 1.0).abs() < 0.001,
            "DimensionWeights must sum to 1.0, got {sum}"
        );
    }
}

/// A quality score decomposed across four orthogonal axes.
///
/// Each field is a normalised score in [0.0, 1.0] unless the caller opts to
/// use a different scale — the gate and composite logic are purely arithmetic.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityDimensions {
    pub correctness: f64,
    pub security: f64,
    pub performance: f64,
    pub maintainability: f64,
}

impl QualityDimensions {
    /// Weighted composite of all four dimensions.
    pub fn composite(&self, weights: &DimensionWeights) -> f64 {
        weights.validate();
        self.correctness * weights.correctness
            + self.security * weights.security
            + self.performance * weights.performance
            + self.maintainability * weights.maintainability
    }

    /// Returns `true` when all dimensions are >= `floor` AND the composite >= `min_composite`.
    pub fn passes_gate(&self, floor: f64, min_composite: f64, weights: &DimensionWeights) -> bool {
        self.correctness >= floor
            && self.security >= floor
            && self.performance >= floor
            && self.maintainability >= floor
            && self.composite(weights) >= min_composite
    }

    /// Build from a single legacy `score_delta` by assigning that value to every dimension.
    ///
    /// Used as a migration path when only a scalar score is available.
    pub fn from_scalar(score_delta: f64) -> Self {
        Self {
            correctness: score_delta,
            security: score_delta,
            performance: score_delta,
            maintainability: score_delta,
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_composite_matches_weighted_sum() {
        let dims = QualityDimensions {
            correctness: 0.9,
            security: 0.8,
            performance: 0.7,
            maintainability: 0.6,
        };
        let weights = DimensionWeights::default();
        let expected = 0.9 * 0.40 + 0.8 * 0.30 + 0.7 * 0.15 + 0.6 * 0.15;
        let got = dims.composite(&weights);
        assert!(
            (got - expected).abs() < 1e-10,
            "composite={got}, expected={expected}"
        );
    }

    #[test]
    fn test_gate_passes_when_all_above_floor() {
        let dims = QualityDimensions {
            correctness: 0.8,
            security: 0.8,
            performance: 0.8,
            maintainability: 0.8,
        };
        let weights = DimensionWeights::default();
        // composite = 0.8 * (0.40+0.30+0.15+0.15) = 0.8
        assert!(dims.passes_gate(0.5, 0.7, &weights));
    }

    #[test]
    fn test_gate_fails_when_one_dimension_below_floor() {
        let dims = QualityDimensions {
            correctness: 0.9,
            security: 0.3, // below floor of 0.5
            performance: 0.9,
            maintainability: 0.9,
        };
        let weights = DimensionWeights::default();
        assert!(!dims.passes_gate(0.5, 0.0, &weights));
    }

    #[test]
    fn test_from_scalar_produces_equal_dimensions() {
        let dims = QualityDimensions::from_scalar(0.75);
        assert_eq!(dims.correctness, 0.75);
        assert_eq!(dims.security, 0.75);
        assert_eq!(dims.performance, 0.75);
        assert_eq!(dims.maintainability, 0.75);
    }

    #[test]
    #[should_panic]
    fn test_weight_validation_panics_on_bad_sum() {
        let bad_weights = DimensionWeights {
            correctness: 0.50,
            security: 0.50,
            performance: 0.50,
            maintainability: 0.50,
        };
        // composite triggers validate() which debug_asserts the sum
        let dims = QualityDimensions::from_scalar(1.0);
        dims.composite(&bad_weights);
    }
}
