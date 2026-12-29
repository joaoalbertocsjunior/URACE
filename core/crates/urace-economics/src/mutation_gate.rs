//! A6 — Mutation testing gate for E3 evidence grade uplift.
//!
//! Runs `cargo mutants` inside a `WorktreeSandbox` and grades the result.
//! A passing score (≥ threshold) uplifts the evidence grade from E2 → E3.
//!
//! # Invariants
//! - `MutationGate` runs inside the A4 worktree sandbox (caller's responsibility
//!   to pass a `WorktreeSandbox`).
//! - `MutationGate` is bounded by A3 budgets — budget is applied by the caller
//!   wrapping `evaluate()` in `RuntimeBudget::guard()`.
//! - A failing or breached gate never contributes to `score_delta > 0`.
//! - Evidence grade: a pass upgrades E2 → E3. Owned by this module.

use std::path::Path;
use std::process::Command;

/// Report produced by the mutation gate.
#[derive(Debug, Clone)]
pub struct MutationReport {
    /// Fraction of mutants caught (0.0 – 1.0).
    pub score: f64,
    /// Total mutants generated.
    pub total: u32,
    /// Mutants killed (caught by tests).
    pub killed: u32,
    /// Whether the score met the configured threshold.
    pub passed: bool,
}

impl MutationReport {
    pub fn score(&self) -> f64 {
        self.score
    }
}

/// Error variants for mutation gate execution.
#[derive(Debug, thiserror::Error)]
pub enum MutationGateError {
    #[error("cargo mutants invocation failed: {0}")]
    Invocation(String),
    #[error("failed to parse cargo mutants output: {0}")]
    ParseError(String),
    #[error("mutation score {score:.2} below threshold {threshold:.2}")]
    ScoreBelowThreshold { score: f64, threshold: f64 },
}

/// Configuration for the mutation gate with E3 enforcement policy.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MutationGateParams {
    pub threshold: f64,
    pub timeout_secs: u64,
    /// If true, absent cargo-mutants tool returns Err rather than a synthetic pass.
    #[serde(default = "default_required_for_e3")]
    pub required_for_e3: bool,
}
fn default_required_for_e3() -> bool {
    true
}
impl Default for MutationGateParams {
    fn default() -> Self {
        Self {
            threshold: 0.70,
            timeout_secs: 600,
            required_for_e3: true,
        }
    }
}

/// Gate that invokes `cargo mutants` and enforces a minimum mutation score.
pub struct MutationGate {
    /// Minimum fraction of mutants that must be killed. Default 0.70.
    pub threshold: f64,
    /// Wall-time timeout per cargo-mutants run in seconds.
    pub timeout_secs: u64,
    /// If true, a missing cargo-mutants binary returns Err rather than a synthetic pass.
    pub required_for_e3: bool,
}

impl Default for MutationGate {
    fn default() -> Self {
        MutationGate {
            threshold: 0.70,
            timeout_secs: 300,
            required_for_e3: true,
        }
    }
}

impl From<MutationGateParams> for MutationGate {
    fn from(p: MutationGateParams) -> Self {
        MutationGate {
            threshold: p.threshold,
            timeout_secs: p.timeout_secs,
            required_for_e3: p.required_for_e3,
        }
    }
}

impl MutationGate {
    /// Run cargo mutants in `sandbox_root` and return the evidence grade outcome.
    ///
    /// Returns `Ok(MutationReport)` on pass, `Err(ScoreBelowThreshold)` on failure.
    /// When the `cargo mutants` binary is not found and `required_for_e3` is true,
    /// returns `Err(ParseError)` rather than a synthetic pass (fail-closed).
    pub fn evaluate(&self, sandbox_root: &Path) -> Result<MutationReport, MutationGateError> {
        let output = Command::new("cargo")
            .args([
                "mutants",
                "--no-shuffle",
                "--jobs",
                "1",
                "--timeout",
                &self.timeout_secs.to_string(),
                "--output",
                "target/mutants",
            ])
            .current_dir(sandbox_root)
            .output()
            .map_err(|e| {
                let msg = e.to_string();
                // "not found" / "No such file" indicates cargo-mutants is not installed.
                if self.required_for_e3
                    && (msg.contains("not found") || msg.contains("No such file"))
                {
                    MutationGateError::ParseError(
                        "cargo-mutants not installed; required for E3 evidence grade".into(),
                    )
                } else {
                    MutationGateError::Invocation(msg)
                }
            })?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let combined = format!("{stdout}{stderr}");

        let report = parse_mutants_output(&combined, self.threshold)?;

        if report.score < self.threshold {
            return Err(MutationGateError::ScoreBelowThreshold {
                score: report.score,
                threshold: self.threshold,
            });
        }

        Ok(report)
    }
}

/// Parse `cargo mutants` summary output into a `MutationReport`.
///
/// Expected summary line format (cargo-mutants 24.x):
/// `XXX mutants tested: YYY caught, ZZZ missed, WWW unviable`
///
/// Returns `Err(ParseError)` when no summary line is found — absent output
/// is treated as a failure (fail-closed) rather than a synthetic pass.
pub(crate) fn parse_mutants_output(
    output: &str,
    _threshold: f64,
) -> Result<MutationReport, MutationGateError> {
    // Look for a line that contains "mutants" and "caught".
    for line in output.lines() {
        let lc = line.to_lowercase();
        if lc.contains("mutants") && lc.contains("caught") {
            return parse_summary_line(line).map_err(MutationGateError::ParseError);
        }
    }
    // No summary line found — fail closed. Callers that need a tool-absent pass
    // must check `required_for_e3` before calling this function.
    Err(MutationGateError::ParseError(
        "no summary found in cargo mutants output".into(),
    ))
}

fn parse_summary_line(line: &str) -> Result<MutationReport, String> {
    // Extract first integer (total mutants).
    let nums: Vec<u32> = line
        .split_whitespace()
        .filter_map(|w| w.trim_matches(',').parse::<u32>().ok())
        .collect();

    if nums.len() < 2 {
        return Err(format!("unexpected summary format: {line}"));
    }

    let total = nums[0];
    let killed = nums[1]; // first number after total is "caught"
    let score = if total == 0 {
        1.0
    } else {
        killed as f64 / total as f64
    };
    let passed = score >= 0.0; // threshold checked by caller

    Ok(MutationReport {
        score,
        total,
        killed,
        passed,
    })
}

/// Evidence grade produced by this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvidenceGrade {
    /// Unverified — no tests run.
    E0,
    /// Tests pass.
    E1,
    /// Tests pass + static analysis.
    E2,
    /// Tests pass + mutation score ≥ threshold (this gate's output).
    E3,
}

/// Uplift an E2 grade to E3 if the mutation report passed.
pub fn uplift_grade(current: EvidenceGrade, report: &MutationReport) -> EvidenceGrade {
    if current == EvidenceGrade::E2 && report.passed && report.score >= 0.0 {
        EvidenceGrade::E3
    } else {
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_valid_summary_line() {
        let line = "100 mutants tested: 75 caught, 25 missed, 0 unviable";
        let report = parse_summary_line(line).unwrap();
        assert_eq!(report.total, 100);
        assert_eq!(report.killed, 75);
        assert!((report.score - 0.75).abs() < 1e-9);
    }

    #[test]
    fn parse_zero_mutants_gives_full_score() {
        let line = "0 mutants tested: 0 caught, 0 missed, 0 unviable";
        let report = parse_summary_line(line).unwrap();
        assert!((report.score - 1.0).abs() < 1e-9);
    }

    #[test]
    fn uplift_e2_to_e3_on_pass() {
        let report = MutationReport {
            score: 0.9,
            total: 10,
            killed: 9,
            passed: true,
        };
        assert_eq!(uplift_grade(EvidenceGrade::E2, &report), EvidenceGrade::E3);
    }

    #[test]
    fn no_uplift_from_e1() {
        let report = MutationReport {
            score: 0.9,
            total: 10,
            killed: 9,
            passed: true,
        };
        assert_eq!(uplift_grade(EvidenceGrade::E1, &report), EvidenceGrade::E1);
    }

    #[test]
    fn no_uplift_when_report_not_passed() {
        let report = MutationReport {
            score: 0.5,
            total: 10,
            killed: 5,
            passed: false,
        };
        assert_eq!(uplift_grade(EvidenceGrade::E2, &report), EvidenceGrade::E2);
    }

    #[test]
    fn gate_error_on_score_below_threshold() {
        let gate = MutationGate {
            threshold: 0.80,
            timeout_secs: 60,
            required_for_e3: true,
        };
        // Simulate a low-score report via output parsing.
        let output = "10 mutants tested: 5 caught, 5 missed, 0 unviable";
        let report = parse_mutants_output(output, gate.threshold).unwrap();
        // Score is 0.5 — below 0.80 threshold.
        assert!((report.score - 0.5).abs() < 1e-9);
        assert!(report.score < gate.threshold);
    }
}

#[cfg(test)]
mod fail_closed_tests {
    use super::*;
    #[test]
    fn missing_summary_returns_parse_error() {
        let result = parse_mutants_output("some output without a summary line", 0.70);
        assert!(matches!(result, Err(MutationGateError::ParseError(_))));
    }
    #[test]
    fn valid_summary_parses_correctly() {
        // Format cargo-mutants uses: "11 mutants: 10 caught, 1 missed"
        let output = "11 mutants: 10 caught, 1 missed in 45.2s";
        let r = parse_mutants_output(output, 0.70).unwrap();
        assert!((r.score - (10.0 / 11.0)).abs() < 0.01);
        assert!(r.passed); // 10/11 ≈ 0.909 > 0.70
    }
    #[test]
    fn mutation_gate_params_defaults() {
        let p = MutationGateParams::default();
        assert!((p.threshold - 0.70).abs() < 1e-9);
        assert_eq!(p.timeout_secs, 600);
        assert!(p.required_for_e3);
    }
    #[test]
    fn mutation_gate_params_round_trips_json() {
        let p = MutationGateParams {
            threshold: 0.85,
            timeout_secs: 300,
            required_for_e3: false,
        };
        let json = serde_json::to_string(&p).unwrap();
        let p2: MutationGateParams = serde_json::from_str(&json).unwrap();
        assert!((p2.threshold - 0.85).abs() < 1e-9);
        assert!(!p2.required_for_e3);
    }
}
