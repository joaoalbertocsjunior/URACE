//! Test-runtime hygiene gate.
//!
//! Enforces the CONTRIBUTING rule: new tests must be sub-linear in runtime
//! versus code size; linear is tolerated when sub-linear is not achievable;
//! super-linear growth fails.
//!
//! The gate compares two `TestSuiteMeasurement`s — a committed baseline and
//! the post-change measurement. Existing tests are **grandfathered**: only
//! the *deltas* between baseline and post matter. If code shrinks or holds
//! steady (`loc_delta <= 0`) the gate short-circuits to `Pass`, since there
//! is no growth to measure.
//!
//! Growth ratio = `(runtime_delta / baseline_runtime) / (loc_delta / baseline_loc)`.
//!
//! * `ratio <= 1.0` → sub-linear or linear — Pass.
//! * `1.0 < ratio <= tolerance` → mildly super-linear within slop — Pass.
//! * `ratio > tolerance` → Fail with reason.

use serde::{Deserialize, Serialize};

use crate::refine_loop::GateOutcome;

/// Snapshot of test-suite size + runtime at a single commit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestSuiteMeasurement {
    /// Wall-clock runtime of `cargo test --workspace -j1` in milliseconds.
    pub total_runtime_ms: u64,
    /// Lines of code counted in the measured scope (typically test files).
    pub total_loc: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestGrowthGateParams {
    /// Maximum allowed `runtime_growth / loc_growth` ratio. Default `1.2`.
    /// A value of `1.0` requires strictly linear-or-better growth; `1.2` tolerates
    /// a 20% slop over linear to absorb warm-up noise.
    #[serde(default = "default_tolerance")]
    pub tolerance: f64,
    /// Minimum LOC delta before the gate activates. Prevents noise when a commit
    /// barely changes test size. Default `10`.
    #[serde(default = "default_min_loc_delta")]
    pub min_loc_delta: u64,
}

fn default_tolerance() -> f64 {
    1.2
}

fn default_min_loc_delta() -> u64 {
    10
}

impl Default for TestGrowthGateParams {
    fn default() -> Self {
        Self {
            tolerance: default_tolerance(),
            min_loc_delta: default_min_loc_delta(),
        }
    }
}

pub struct TestGrowthGate {
    params: TestGrowthGateParams,
}

impl TestGrowthGate {
    pub fn new(params: TestGrowthGateParams) -> Self {
        Self { params }
    }

    /// Evaluate the gate against a committed baseline and the post-change
    /// measurement.
    pub fn evaluate(
        &self,
        baseline: &TestSuiteMeasurement,
        post: &TestSuiteMeasurement,
    ) -> GateOutcome {
        let loc_delta = post.total_loc as i64 - baseline.total_loc as i64;

        if loc_delta <= 0 {
            return GateOutcome::Pass;
        }

        if (loc_delta as u64) < self.params.min_loc_delta {
            return GateOutcome::Pass;
        }

        if baseline.total_loc == 0 || baseline.total_runtime_ms == 0 {
            return GateOutcome::Pass;
        }

        let runtime_delta = post.total_runtime_ms as i64 - baseline.total_runtime_ms as i64;

        if runtime_delta <= 0 {
            return GateOutcome::Pass;
        }

        let runtime_growth = runtime_delta as f64 / baseline.total_runtime_ms as f64;
        let loc_growth = loc_delta as f64 / baseline.total_loc as f64;

        let ratio = runtime_growth / loc_growth;

        if ratio <= self.params.tolerance {
            GateOutcome::Pass
        } else {
            GateOutcome::Fail {
                reason: format!(
                    "test-suite runtime grew {:.1}% while LOC grew {:.1}% \
                     (ratio {:.2} > tolerance {:.2}); new tests must be \
                     sub-linear or linear in runtime vs LOC",
                    runtime_growth * 100.0,
                    loc_growth * 100.0,
                    ratio,
                    self.params.tolerance,
                ),
                score: 0.0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> TestGrowthGate {
        TestGrowthGate::new(TestGrowthGateParams::default())
    }

    #[test]
    fn sublinear_growth_passes() {
        let base = TestSuiteMeasurement {
            total_runtime_ms: 10_000,
            total_loc: 1_000,
        };
        let post = TestSuiteMeasurement {
            total_runtime_ms: 10_500,
            total_loc: 1_200,
        };
        matches_pass(gate().evaluate(&base, &post));
    }

    #[test]
    fn linear_growth_passes_within_tolerance() {
        let base = TestSuiteMeasurement {
            total_runtime_ms: 10_000,
            total_loc: 1_000,
        };
        let post = TestSuiteMeasurement {
            total_runtime_ms: 12_000,
            total_loc: 1_200,
        };
        matches_pass(gate().evaluate(&base, &post));
    }

    #[test]
    fn superlinear_growth_fails() {
        let base = TestSuiteMeasurement {
            total_runtime_ms: 10_000,
            total_loc: 1_000,
        };
        let post = TestSuiteMeasurement {
            total_runtime_ms: 20_000,
            total_loc: 1_100,
        };
        matches_fail(gate().evaluate(&base, &post));
    }

    #[test]
    fn loc_shrink_skips_gate() {
        let base = TestSuiteMeasurement {
            total_runtime_ms: 10_000,
            total_loc: 1_000,
        };
        let post = TestSuiteMeasurement {
            total_runtime_ms: 50_000,
            total_loc: 500,
        };
        matches_pass(gate().evaluate(&base, &post));
    }

    #[test]
    fn tiny_loc_delta_skips_gate() {
        let base = TestSuiteMeasurement {
            total_runtime_ms: 10_000,
            total_loc: 1_000,
        };
        let post = TestSuiteMeasurement {
            total_runtime_ms: 50_000,
            total_loc: 1_003,
        };
        matches_pass(gate().evaluate(&base, &post));
    }

    #[test]
    fn runtime_dropped_passes() {
        let base = TestSuiteMeasurement {
            total_runtime_ms: 10_000,
            total_loc: 1_000,
        };
        let post = TestSuiteMeasurement {
            total_runtime_ms: 9_000,
            total_loc: 1_200,
        };
        matches_pass(gate().evaluate(&base, &post));
    }

    #[test]
    fn tolerance_boundary_passes() {
        let p = TestGrowthGateParams {
            tolerance: 1.2,
            min_loc_delta: 10,
        };
        let g = TestGrowthGate::new(p);
        let base = TestSuiteMeasurement {
            total_runtime_ms: 10_000,
            total_loc: 1_000,
        };
        let post = TestSuiteMeasurement {
            total_runtime_ms: 11_200,
            total_loc: 1_100,
        };
        matches_pass(g.evaluate(&base, &post));
    }

    #[test]
    fn zero_baseline_skipped() {
        let base = TestSuiteMeasurement {
            total_runtime_ms: 0,
            total_loc: 0,
        };
        let post = TestSuiteMeasurement {
            total_runtime_ms: 1,
            total_loc: 1,
        };
        matches_pass(gate().evaluate(&base, &post));
    }

    fn matches_pass(o: GateOutcome) {
        assert!(matches!(o, GateOutcome::Pass), "expected Pass, got {:?}", o);
    }
    fn matches_fail(o: GateOutcome) {
        assert!(
            matches!(o, GateOutcome::Fail { .. }),
            "expected Fail, got {:?}",
            o
        );
    }
}
