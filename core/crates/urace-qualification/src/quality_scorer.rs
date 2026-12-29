//! `quality_scorer` — trait and heuristic implementation for work quality scoring.
//!
//! `HeuristicQualityScorer` combines four signals into a single [0.0, 1.0] score:
//! test pass rate, diff coverage, token efficiency, and a regression guard.

use regex_lite::Regex;

/// Input bundle passed to `QualityScorer::score()`.
pub struct QualityScoringInput {
    pub work_id: String,
    pub diff: String,
    pub test_output: String,
    pub tokens_used: u64,
    pub wall_seconds: u64,
    pub baseline_score: f64,
}

/// Errors returned by `QualityScorer::score()`.
#[derive(Debug, thiserror::Error)]
pub enum QualityScorerError {
    #[error("not enough information to score")]
    NotEnoughInformation,
    #[error("scoring failed: {0}")]
    ScoringFailed(String),
}

/// Computes a quality score in [0.0, 1.0] for a completed work item.
pub trait QualityScorer: Send + Sync {
    fn score(&self, input: &QualityScoringInput) -> Result<f64, QualityScorerError>;
}

// ── HeuristicQualityScorer ────────────────────────────────────────────────────

/// Stateless heuristic scorer. No fields — construct with `HeuristicQualityScorer`.
pub struct HeuristicQualityScorer;

impl QualityScorer for HeuristicQualityScorer {
    fn score(&self, input: &QualityScoringInput) -> Result<f64, QualityScorerError> {
        // Signal 1: test pass rate (weight 0.50)
        let test_pass_rate = compute_test_pass_rate(&input.test_output);

        // Signal 2: diff coverage (weight 0.25)
        let diff_coverage = compute_diff_coverage(&input.diff);

        // Signal 3: efficiency (weight 0.15)
        let efficiency = compute_efficiency(input.tokens_used);

        // Signal 4: regression guard (weight 0.10) — computed last using partial sum
        let partial = 0.50 * test_pass_rate + 0.25 * diff_coverage + 0.15 * efficiency;
        let regression_guard = if partial >= input.baseline_score - 0.05 {
            1.0_f64
        } else {
            0.0_f64
        };

        let score = (0.50 * test_pass_rate
            + 0.25 * diff_coverage
            + 0.15 * efficiency
            + 0.10 * regression_guard)
            .clamp(0.0, 1.0);

        Ok(score)
    }
}

// ── Signal helpers ────────────────────────────────────────────────────────────

/// Parses `"test result: ok. N passed; M failed"` from test output.
/// Returns 0.5 if the line is not found, 1.0 if found with 0 failures.
fn compute_test_pass_rate(test_output: &str) -> f64 {
    let re = Regex::new(r"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed")
        .expect("static regex is valid");

    if let Some(caps) = re.captures(test_output) {
        let passed: u64 = caps[1].parse().unwrap_or(0);
        let failed: u64 = caps[2].parse().unwrap_or(0);
        let total = passed + failed;
        if total == 0 {
            return 1.0;
        }
        passed as f64 / total as f64
    } else {
        // Line not found — default to 0.5 (unknown outcome, not failure).
        0.5
    }
}

/// Counts lines starting with `+` or `-` (excluding `+++`/`---` headers).
/// Score = min(1.0, changed_lines / 10.0). Empty diff → 0.0.
fn compute_diff_coverage(diff: &str) -> f64 {
    if diff.is_empty() {
        return 0.0;
    }
    let changed: usize = diff
        .lines()
        .filter(|l| {
            (l.starts_with('+') && !l.starts_with("+++"))
                || (l.starts_with('-') && !l.starts_with("---"))
        })
        .count();
    (changed as f64 / 10.0).min(1.0)
}

/// Token efficiency: max(0.0, 1.0 - tokens_used / 100_000).
fn compute_efficiency(tokens_used: u64) -> f64 {
    (1.0_f64 - tokens_used as f64 / 100_000.0).max(0.0)
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn scorer() -> HeuristicQualityScorer {
        HeuristicQualityScorer
    }

    fn input_with(
        diff: &str,
        test_output: &str,
        tokens_used: u64,
        baseline_score: f64,
    ) -> QualityScoringInput {
        QualityScoringInput {
            work_id: "test-work".to_string(),
            diff: diff.to_string(),
            test_output: test_output.to_string(),
            tokens_used,
            wall_seconds: 10,
            baseline_score,
        }
    }

    // Test 1: all tests pass + non-empty diff → score > 0.7
    #[test]
    fn all_tests_pass() {
        let inp = input_with(
            "+fn foo() {}\n+fn bar() {}\n",
            "test result: ok. 10 passed; 0 failed\n",
            1_000,
            0.0,
        );
        let score = scorer().score(&inp).unwrap();
        assert!(
            score > 0.7,
            "expected score > 0.7 for all-pass scenario, got {score}"
        );
    }

    // Test 2: mixed pass/fail — test_pass_rate component == 0.5
    #[test]
    fn mixed_pass_fail() {
        // With 5 passed / 5 failed, test_pass_rate = 0.5.
        // diff="", tokens=0, baseline=0 → partial = 0.50*0.5 + 0.25*0.0 + 0.15*1.0 = 0.40
        // regression_guard: 0.40 >= 0.0-0.05 → 1.0
        // score = 0.40 + 0.10 = 0.50
        let inp = input_with("", "test result: FAILED. 5 passed; 5 failed\n", 0, 0.0);
        let score = scorer().score(&inp).unwrap();
        // Verify test_pass_rate contributed 0.5*0.50 = 0.25
        // With empty diff and 0 tokens: score = 0.50*0.5 + 0.25*0.0 + 0.15*1.0 + 0.10*1.0 = 0.50
        assert!((score - 0.50).abs() < 1e-9, "expected 0.50, got {score}");
    }

    // Test 3: empty diff → diff_coverage == 0.0
    #[test]
    fn empty_diff_penalised() {
        let dc = compute_diff_coverage("");
        assert_eq!(dc, 0.0, "empty diff must yield diff_coverage 0.0");
    }

    // Test 4: 50 changed lines → diff_coverage == 1.0
    #[test]
    fn large_diff_capped() {
        let diff: String = (0..50).map(|_| "+line\n").collect();
        let dc = compute_diff_coverage(&diff);
        assert_eq!(dc, 1.0, "50 changed lines must cap diff_coverage at 1.0");
    }

    // Test 5: token efficiency boundary
    #[test]
    fn token_efficiency_boundary() {
        assert_eq!(
            compute_efficiency(100_000),
            0.0,
            "100k tokens → efficiency 0.0"
        );
        assert_eq!(compute_efficiency(0), 1.0, "0 tokens → efficiency 1.0");
    }

    // Test 6: regression guard triggers when partial score << baseline
    #[test]
    fn regression_guard_triggers() {
        // baseline=0.9; use 0 tokens (eff=1.0), empty diff (dc=0.0), no test output (tpr=0.5)
        // partial = 0.50*0.5 + 0.25*0.0 + 0.15*1.0 = 0.40
        // 0.40 >= 0.9 - 0.05 = 0.85? NO → regression_guard = 0.0
        let inp = input_with("", "", 0, 0.9);
        let score = scorer().score(&inp).unwrap();
        // score = 0.40 + 0.10*0.0 = 0.40
        assert!(
            (score - 0.40).abs() < 1e-9,
            "regression guard must be 0.0 when partial < baseline-0.05; score={score}"
        );
    }

    // Test 7: missing test output defaults test_pass_rate to 0.5 (not 0.0)
    #[test]
    fn no_test_output_defaults_to_half() {
        let tpr = compute_test_pass_rate("");
        assert_eq!(
            tpr, 0.5,
            "empty test_output must default test_pass_rate to 0.5"
        );
    }
}
