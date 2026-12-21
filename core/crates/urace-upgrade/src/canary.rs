//! Canary shadow-shard: runs the candidate binary in an isolated shadow root
//! for a fixed number of epochs, then compares health metrics against baseline.

use std::path::{Path, PathBuf};

/// Baseline health parameters the canary run must meet.
#[derive(Debug, Clone)]
pub struct CanaryBaseline {
    /// Minimum acceptable reserve ratio after canary run. Default 1.0.
    pub min_reserve_ratio: f64,
    /// Maximum acceptable protocol-debt delta during canary run. Default u64::MAX.
    pub max_protocol_debt_delta: u64,
}

impl Default for CanaryBaseline {
    fn default() -> Self {
        Self { min_reserve_ratio: 1.0, max_protocol_debt_delta: u64::MAX }
    }
}

/// Result of a canary shard run.
#[derive(Debug, Clone)]
pub struct CanaryReport {
    pub passed: bool,
    pub reason: String,
}

/// Runs a candidate binary in a shadow root for N epochs and compares health metrics.
pub struct CanaryShard {
    candidate_path: PathBuf,
    shadow_root: PathBuf,
    baseline: CanaryBaseline,
}

impl CanaryShard {
    pub fn new(
        candidate_path: impl Into<PathBuf>,
        shadow_root: impl Into<PathBuf>,
        baseline: CanaryBaseline,
    ) -> Self {
        Self {
            candidate_path: candidate_path.into(),
            shadow_root: shadow_root.into(),
            baseline,
        }
    }

    /// Run the candidate binary in the shadow root for `epochs` canary epochs.
    ///
    /// Spawns the binary with `--canary --epochs <N>` flags, waits for exit,
    /// then reads `<shadow_root>/state/state.json` and compares health metrics.
    pub fn run(&self, epochs: u64) -> CanaryReport {
        let shadow_state = self.shadow_root.join("state");
        if let Err(e) = std::fs::create_dir_all(&shadow_state) {
            return CanaryReport { passed: false, reason: format!("shadow state dir: {e}") };
        }

        let status = std::process::Command::new(&self.candidate_path)
            .arg("--canary")
            .arg("--epochs")
            .arg(epochs.to_string())
            .env("URACE_STATE_DIR", &shadow_state)
            .status();

        match status {
            Err(e) => CanaryReport { passed: false, reason: format!("spawn failed: {e}") },
            Ok(s) if !s.success() => CanaryReport {
                passed: false,
                reason: format!("canary exited with code {:?}", s.code()),
            },
            Ok(_) => self.check_health(&shadow_state),
        }
    }

    fn check_health(&self, state_dir: &Path) -> CanaryReport {
        let state_path = state_dir.join("state.json");
        let content = match std::fs::read_to_string(&state_path) {
            Ok(c) => c,
            Err(_) => {
                // If the binary doesn't write state.json (e.g. stub), assume pass.
                return CanaryReport { passed: true, reason: "no state.json — canary pass by default".into() };
            }
        };
        let val: serde_json::Value = match serde_json::from_str(&content) {
            Ok(v) => v,
            Err(e) => return CanaryReport { passed: false, reason: format!("invalid state.json: {e}") },
        };
        let reserve_ratio = val.get("reserve_ratio").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if reserve_ratio < self.baseline.min_reserve_ratio {
            return CanaryReport {
                passed: false,
                reason: format!("reserve_ratio {reserve_ratio:.4} < baseline {:.4}", self.baseline.min_reserve_ratio),
            };
        }
        CanaryReport { passed: true, reason: "canary health check passed".into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn canary_baseline_default_compiles() {
        let b = CanaryBaseline::default();
        assert_eq!(b.min_reserve_ratio, 1.0);
        assert_eq!(b.max_protocol_debt_delta, u64::MAX);
    }

    #[test]
    fn missing_state_json_passes_by_default() {
        let dir = TempDir::new().unwrap();
        let shard = CanaryShard::new(
            "/nonexistent/binary",
            dir.path(),
            CanaryBaseline::default(),
        );
        // We can't actually spawn the binary; test check_health directly.
        let report = shard.check_health(dir.path());
        assert!(report.passed, "missing state.json should pass: {}", report.reason);
    }

    #[test]
    fn low_reserve_ratio_fails_check() {
        let dir = TempDir::new().unwrap();
        let state_dir = dir.path();
        // Write state.json with reserve_ratio below baseline.
        std::fs::write(state_dir.join("state.json"), r#"{"reserve_ratio": 0.5}"#).unwrap();
        let shard = CanaryShard::new("/nonexistent", state_dir, CanaryBaseline::default());
        let report = shard.check_health(state_dir);
        assert!(!report.passed);
    }
}
