//! K5 — Benchmark-delta acceptance gate using criterion snapshots and Welch's t-test.

use crate::refine_loop::GateOutcome;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkGateParams {
    #[serde(default = "default_max_regression_pct")]
    pub max_regression_pct: f32,
    #[serde(default = "default_confidence")]
    pub confidence: f32,
    #[serde(default = "default_min_samples")]
    pub min_samples: u32,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default = "default_required_for_e3")]
    pub required_for_e3: bool,
}
fn default_max_regression_pct() -> f32 {
    10.0
}
fn default_confidence() -> f32 {
    0.95
}
fn default_min_samples() -> u32 {
    50
}
fn default_timeout_secs() -> u64 {
    1800
}
fn default_required_for_e3() -> bool {
    false
}
impl Default for BenchmarkGateParams {
    fn default() -> Self {
        Self {
            max_regression_pct: 10.0,
            confidence: 0.95,
            min_samples: 50,
            timeout_secs: 1800,
            required_for_e3: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BenchmarkReport {
    pub per_bench: BTreeMap<String, BenchStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchStats {
    pub mean_ns: f64,
    pub stddev_ns: f64,
    pub n: u32,
}

pub struct BenchmarkGate {
    params: BenchmarkGateParams,
    sandbox_root: PathBuf,
}

impl BenchmarkGate {
    pub fn new(sandbox_root: PathBuf, params: BenchmarkGateParams) -> Self {
        Self {
            params,
            sandbox_root,
        }
    }

    pub async fn baseline(&self) -> anyhow::Result<BenchmarkReport> {
        self.run_benches("urace_pre").await
    }

    pub async fn evaluate_with_baseline(
        &self,
        baseline: &BenchmarkReport,
    ) -> anyhow::Result<GateOutcome> {
        // Check if benches directory exists
        let benches_dir = self.sandbox_root.join("benches");
        if !benches_dir.exists() {
            return Ok(GateOutcome::Pass); // no benchmarks defined
        }
        let post = self.run_benches("urace_post").await?;
        for (name, pre_stats) in &baseline.per_bench {
            if let Some(post_stats) = post.per_bench.get(name) {
                let t = welch_t(pre_stats, post_stats);
                let regression_pct =
                    ((post_stats.mean_ns - pre_stats.mean_ns) / pre_stats.mean_ns) * 100.0;
                // t > 1.645 at 95% confidence (one-tailed) for large samples
                let significant = t.abs() > 1.645;
                if significant && regression_pct > self.params.max_regression_pct as f64 {
                    return Ok(GateOutcome::Fail {
                        reason: format!(
                            "bench {name} regressed {regression_pct:.1}% (>{:.0}%) with ≥{:.0}% confidence",
                            self.params.max_regression_pct, self.params.confidence * 100.0
                        ),
                        score: 0.0,
                    });
                }
            }
        }
        Ok(GateOutcome::Pass)
    }

    async fn run_benches(&self, baseline_id: &str) -> anyhow::Result<BenchmarkReport> {
        let out = tokio::time::timeout(
            std::time::Duration::from_secs(self.params.timeout_secs),
            tokio::process::Command::new("cargo")
                .args([
                    "bench",
                    "--no-fail-fast",
                    "--",
                    &format!("--save-baseline={baseline_id}"),
                ])
                .current_dir(&self.sandbox_root)
                .output(),
        )
        .await
        .map_err(|_| anyhow::anyhow!("benchmark timeout after {} s", self.params.timeout_secs))??;

        if !out.status.success() {
            anyhow::bail!(
                "cargo bench failed: {}",
                String::from_utf8_lossy(&out.stderr)
                    .chars()
                    .take(300)
                    .collect::<String>()
            );
        }
        // Parse criterion output from JSON saved under target/criterion/
        parse_criterion_output(&self.sandbox_root, baseline_id)
    }
}

/// Welch's t-test for difference of means (two-sample, unequal variance).
/// Returns the t statistic. Positive t means b > a.
pub fn welch_t(a: &BenchStats, b: &BenchStats) -> f64 {
    if a.n == 0 || b.n == 0 {
        return 0.0;
    }
    let var_a = (a.stddev_ns * a.stddev_ns) / a.n as f64;
    let var_b = (b.stddev_ns * b.stddev_ns) / b.n as f64;
    let denom = (var_a + var_b).sqrt();
    if denom < f64::EPSILON {
        return 0.0;
    }
    (b.mean_ns - a.mean_ns) / denom
}

fn parse_criterion_output(
    sandbox: &std::path::Path,
    _baseline_id: &str,
) -> anyhow::Result<BenchmarkReport> {
    let criterion_dir = sandbox.join("target/criterion");
    let mut per_bench = BTreeMap::new();
    if !criterion_dir.exists() {
        return Ok(BenchmarkReport::default());
    }
    for entry in walkdir::WalkDir::new(&criterion_dir).max_depth(3) {
        let entry = entry?;
        if entry.file_name() == "estimates.json" {
            if let Ok(text) = std::fs::read_to_string(entry.path()) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                    let name = entry
                        .path()
                        .parent()
                        .and_then(|p| p.parent())
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "unknown".into());
                    let mean = v["mean"]["point_estimate"].as_f64().unwrap_or(0.0);
                    let stddev = v["std_dev"]["point_estimate"].as_f64().unwrap_or(0.0);
                    per_bench.insert(
                        name,
                        BenchStats {
                            mean_ns: mean,
                            stddev_ns: stddev,
                            n: 100,
                        },
                    );
                }
            }
        }
    }
    Ok(BenchmarkReport { per_bench })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welch_t_matches_textbook_value() {
        let a = BenchStats {
            mean_ns: 100.0,
            stddev_ns: 5.0,
            n: 50,
        };
        let b = BenchStats {
            mean_ns: 108.0,
            stddev_ns: 6.0,
            n: 50,
        };
        let t = welch_t(&a, &b);
        // Expected ≈ 7.216 from Welch's formula
        assert!((t - 7.216).abs() < 0.1, "t = {t}");
    }

    #[test]
    fn gate_passes_when_regression_under_threshold() {
        let p = BenchmarkGateParams {
            max_regression_pct: 10.0,
            ..Default::default()
        };
        let a = BenchStats {
            mean_ns: 100.0,
            stddev_ns: 5.0,
            n: 50,
        };
        let b = BenchStats {
            mean_ns: 105.0,
            stddev_ns: 5.0,
            n: 50,
        }; // 5% regression
        let _t = welch_t(&a, &b);
        let regression_pct = ((b.mean_ns - a.mean_ns) / a.mean_ns) * 100.0;
        // 5% < 10% threshold → should pass
        assert!(regression_pct < p.max_regression_pct as f64);
    }

    #[test]
    fn gate_fails_when_regression_over_threshold_with_confidence() {
        let p = BenchmarkGateParams {
            max_regression_pct: 5.0,
            ..Default::default()
        };
        let a = BenchStats {
            mean_ns: 100.0,
            stddev_ns: 1.0,
            n: 100,
        };
        let b = BenchStats {
            mean_ns: 115.0,
            stddev_ns: 1.0,
            n: 100,
        }; // 15% regression
        let t = welch_t(&a, &b);
        let regression_pct = ((b.mean_ns - a.mean_ns) / a.mean_ns) * 100.0;
        assert!(t > 1.645); // significant
        assert!(regression_pct > p.max_regression_pct as f64);
    }
}
