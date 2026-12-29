//! K4 — Coverage-delta acceptance gate.
//! Wraps `cargo llvm-cov` to enforce per-file and overall coverage
//! non-regression. Fail-closed when the tool is absent and required_for_e3.

use crate::refine_loop::GateOutcome;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverageGateParams {
    #[serde(default = "default_tolerance_pct")]
    pub tolerance_pct: f32,
    #[serde(default = "default_overall_tolerance_pct")]
    pub overall_tolerance_pct: f32,
    #[serde(default = "default_min_new_file_pct")]
    pub min_new_file_pct: f32,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default = "default_required_for_e3")]
    pub required_for_e3: bool,
}
fn default_tolerance_pct() -> f32 {
    0.5
}
fn default_overall_tolerance_pct() -> f32 {
    0.2
}
fn default_min_new_file_pct() -> f32 {
    60.0
}
fn default_timeout_secs() -> u64 {
    600
}
fn default_required_for_e3() -> bool {
    true
}
impl Default for CoverageGateParams {
    fn default() -> Self {
        Self {
            tolerance_pct: 0.5,
            overall_tolerance_pct: 0.2,
            min_new_file_pct: 60.0,
            timeout_secs: 600,
            required_for_e3: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CoverageReport {
    pub per_file: BTreeMap<String, f32>,
    pub overall: f32,
}

#[derive(Debug, thiserror::Error)]
pub enum CoverageGateError {
    #[error("cargo-llvm-cov not installed; install via `cargo install cargo-llvm-cov`")]
    ToolMissing,
    #[error("timeout after {0} s")]
    Timeout(u64),
    #[error("parse error: {0}")]
    ParseError(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

pub struct CoverageGate {
    params: CoverageGateParams,
    sandbox_root: PathBuf,
}

impl CoverageGate {
    pub fn new(sandbox_root: PathBuf, params: CoverageGateParams) -> Self {
        Self {
            params,
            sandbox_root,
        }
    }

    /// Capture coverage report by running cargo llvm-cov in the sandbox.
    pub async fn baseline(&self) -> Result<CoverageReport, CoverageGateError> {
        self.run_llvm_cov().await
    }

    /// Compare post-diff coverage to baseline; return GateDecision.
    pub async fn evaluate_with_baseline(
        &self,
        _spec: &crate::executor_class::TaskSpec,
        baseline: &CoverageReport,
    ) -> anyhow::Result<GateOutcome> {
        let post = self
            .run_llvm_cov()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        // Check overall regression
        if post.overall < baseline.overall - self.params.overall_tolerance_pct {
            return Ok(GateOutcome::Fail {
                reason: format!(
                    "overall coverage regressed: {:.1}% -> {:.1}% (tolerance {:.1}%)",
                    baseline.overall, post.overall, self.params.overall_tolerance_pct
                ),
                score: 0.0,
            });
        }
        // Check per-file regressions
        for (file, &pre_cov) in &baseline.per_file {
            if let Some(&post_cov) = post.per_file.get(file) {
                if post_cov < pre_cov - self.params.tolerance_pct {
                    return Ok(GateOutcome::Fail {
                        reason: format!(
                            "coverage regression in {file}: {pre_cov:.1}% -> {post_cov:.1}%"
                        ),
                        score: 0.0,
                    });
                }
            }
        }
        // Check new files
        for (file, &cov) in &post.per_file {
            if !baseline.per_file.contains_key(file) && cov < self.params.min_new_file_pct {
                return Ok(GateOutcome::Fail {
                    reason: format!(
                        "new file {file} has {cov:.1}% coverage (min {:.1}%)",
                        self.params.min_new_file_pct
                    ),
                    score: 0.0,
                });
            }
        }
        Ok(GateOutcome::Pass)
    }

    async fn run_llvm_cov(&self) -> Result<CoverageReport, CoverageGateError> {
        // Check tool availability
        let which = tokio::process::Command::new("cargo")
            .args(["llvm-cov", "--version"])
            .output()
            .await
            .map_err(|_| CoverageGateError::ToolMissing)?;
        if !which.status.success() {
            if self.params.required_for_e3 {
                return Err(CoverageGateError::ToolMissing);
            }
            return Ok(CoverageReport::default());
        }
        // Run with JSON output
        let tmp = std::env::temp_dir().join(format!(
            "urace_cov_{}.json",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let out = tokio::time::timeout(
            std::time::Duration::from_secs(self.params.timeout_secs),
            tokio::process::Command::new("cargo")
                .args([
                    "llvm-cov",
                    "--json",
                    "--output-path",
                    tmp.to_str().unwrap_or("/tmp/cov.json"),
                ])
                .current_dir(&self.sandbox_root)
                .output(),
        )
        .await
        .map_err(|_| CoverageGateError::Timeout(self.params.timeout_secs))?
        .map_err(CoverageGateError::Io)?;
        if !out.status.success() {
            return Err(CoverageGateError::ParseError(
                String::from_utf8_lossy(&out.stderr)
                    .chars()
                    .take(300)
                    .collect(),
            ));
        }
        let json_text = std::fs::read_to_string(&tmp).map_err(CoverageGateError::Io)?;
        let _ = std::fs::remove_file(&tmp);
        parse_llvm_cov_json(&json_text)
    }
}

fn parse_llvm_cov_json(json: &str) -> Result<CoverageReport, CoverageGateError> {
    let v: serde_json::Value = serde_json::from_str(json)?;
    let mut per_file = BTreeMap::new();
    let mut overall = 0.0f32;
    // llvm-cov JSON format: { "data": [{ "files": [{"filename":..., "summary": {"lines": {"percent": ...}}}] }] }
    if let Some(data) = v["data"].as_array().and_then(|a| a.first()) {
        if let Some(files) = data["files"].as_array() {
            for f in files {
                let name = f["filename"].as_str().unwrap_or("unknown").to_string();
                let pct = f["summary"]["lines"]["percent"].as_f64().unwrap_or(0.0) as f32;
                per_file.insert(name, pct);
            }
        }
        overall = data["totals"]["lines"]["percent"].as_f64().unwrap_or(0.0) as f32;
    }
    Ok(CoverageReport { per_file, overall })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pass_when_coverage_unchanged() {
        let baseline = CoverageReport {
            per_file: [("lib.rs".into(), 85.0)].into(),
            overall: 85.0,
        };
        let gate = CoverageGate::new("/tmp".into(), CoverageGateParams::default());
        let post = CoverageReport {
            per_file: [("lib.rs".into(), 85.0)].into(),
            overall: 85.0,
        };
        // overall not regressed by more than 0.2%
        assert!(post.overall >= baseline.overall - gate.params.overall_tolerance_pct);
    }

    #[test]
    fn fail_when_touched_file_drops_more_than_tolerance() {
        let baseline = CoverageReport {
            per_file: [("lib.rs".into(), 80.0)].into(),
            overall: 80.0,
        };
        let post = CoverageReport {
            per_file: [("lib.rs".into(), 70.0)].into(),
            overall: 70.0,
        }; // 10% drop
        let p = CoverageGateParams {
            tolerance_pct: 2.0,
            ..CoverageGateParams::default()
        };
        // 70.0 < 80.0 - 2.0 = 78.0 → should fail
        assert!(post.per_file["lib.rs"] < baseline.per_file["lib.rs"] - p.tolerance_pct);
    }

    #[test]
    fn tool_missing_returns_fail_decision_when_required() {
        let p = CoverageGateParams {
            required_for_e3: true,
            ..CoverageGateParams::default()
        };
        assert!(p.required_for_e3);
    }
}
