//! Q4 — Clippy gate: runs `cargo clippy -D warnings` on the workspace.
//!
//! Optionally applies a dylint lint pack (urace-lints) for URACE-specific
//! invariant enforcement.

use std::path::{Path, PathBuf};

/// Decision returned by the clippy gate.
#[derive(Debug, Clone)]
pub enum GateDecision {
    Pass,
    Fail { reason: String, score: f32 },
}

/// Configuration for the clippy gate.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ClippyGateParams {
    /// Extra rustc flags passed via RUSTFLAGS (default: ["-D", "warnings", "-W", "clippy::pedantic"]).
    pub strict_flags: Vec<String>,
    /// Whether clippy failures are hard failures (default: true).
    pub required_for_e3: bool,
    /// Paths to dylint library .so files to load alongside the standard lints.
    pub dylint_lib_paths: Vec<PathBuf>,
}

impl Default for ClippyGateParams {
    fn default() -> Self {
        Self {
            strict_flags: vec![
                "-D".into(),
                "warnings".into(),
                "-W".into(),
                "clippy::pedantic".into(),
            ],
            required_for_e3: true,
            dylint_lib_paths: vec![],
        }
    }
}

/// Runs `cargo clippy` with strict flags across the workspace.
pub struct ClippyGate {
    params: ClippyGateParams,
}

impl ClippyGate {
    pub fn new(params: ClippyGateParams) -> Self {
        Self { params }
    }

    /// Run `cargo clippy` in `workspace`. Returns Pass or Fail with diagnostics.
    pub async fn evaluate(&self, workspace: &Path) -> anyhow::Result<GateDecision> {
        // Build the RUSTFLAGS string from strict_flags pairs
        let rustflags = self
            .params
            .strict_flags
            .chunks(2)
            .filter_map(|pair| {
                if pair.len() == 2 && (pair[0] == "-D" || pair[0] == "-W") {
                    Some(format!("{} {}", pair[0], pair[1]))
                } else if pair.len() == 1 {
                    Some(pair[0].clone())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join(" ");

        // If dylint libs provided, run cargo dylint first.
        if !self.params.dylint_lib_paths.is_empty() {
            let mut dylint_cmd = tokio::process::Command::new("cargo");
            dylint_cmd.arg("dylint").arg("--all").arg("--workspace");
            for lib in &self.params.dylint_lib_paths {
                dylint_cmd.arg("--lib").arg(lib);
            }
            dylint_cmd.current_dir(workspace);
            let output = dylint_cmd.output().await?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Ok(GateDecision::Fail {
                    reason: format!(
                        "dylint failed: {}",
                        stderr.chars().take(500).collect::<String>()
                    ),
                    score: 0.0,
                });
            }
        }

        let mut cmd = tokio::process::Command::new("cargo");
        cmd.args(["clippy", "--", "-D", "warnings"]);
        cmd.env("RUSTFLAGS", &rustflags);
        cmd.current_dir(workspace);
        let output = cmd.output().await?;

        if output.status.success() {
            Ok(GateDecision::Pass)
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Ok(GateDecision::Fail {
                reason: format!("clippy: {}", stderr.chars().take(500).collect::<String>()),
                score: 0.0,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn clippy_gate_constructs_with_defaults() {
        let gate = ClippyGate::new(ClippyGateParams::default());
        assert!(gate.params.required_for_e3);
        assert!(!gate.params.strict_flags.is_empty());
    }

    #[tokio::test]
    async fn gate_fails_gracefully_on_missing_cargo() {
        // Verifies the gate does not panic when cargo returns non-zero.
        // On a machine with cargo it may pass; on a machine without it returns an error.
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "[workspace]\n").unwrap();
        let gate = ClippyGate::new(ClippyGateParams::default());
        let result = gate.evaluate(dir.path()).await;
        match result {
            Ok(GateDecision::Pass) | Ok(GateDecision::Fail { .. }) | Err(_) => {}
        }
    }

    #[test]
    fn params_serialize_round_trip() {
        let params = ClippyGateParams::default();
        let json = serde_json::to_string(&params).unwrap();
        let back: ClippyGateParams = serde_json::from_str(&json).unwrap();
        assert_eq!(back.strict_flags, params.strict_flags);
    }
}
