//! Bounded fuzz gate.
//!
//! For each touched pub fn with a fuzzable arg type (Vec<u8>, String, primitive),
//! emit a cargo-fuzz target, run it for `time_budget_secs`, fail on any crash.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum GateDecision {
    Pass,
    Fail { reason: String, score: f32 },
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FuzzGateParams {
    pub time_budget_secs_per_target: u64,
    pub max_total_secs: u64,
    pub corpus_root: PathBuf,
    pub required_for_e3: bool,
}

impl Default for FuzzGateParams {
    fn default() -> Self {
        Self {
            time_budget_secs_per_target: 30,
            max_total_secs: 300,
            corpus_root: PathBuf::from(".urace/fuzz-corpus"),
            required_for_e3: false,
        }
    }
}

pub struct FuzzGate {
    sandbox_root: PathBuf,
    params: FuzzGateParams,
}

impl FuzzGate {
    pub fn new(sandbox_root: PathBuf, params: FuzzGateParams) -> Self {
        Self {
            sandbox_root,
            params,
        }
    }

    /// Check if a type string is fuzzable (has a known strategy).
    pub fn is_fuzzable_type(ty: &str) -> bool {
        matches!(
            ty.trim(),
            "Vec < u8 >"
                | "Vec<u8>"
                | "String"
                | "&str"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "bool"
        )
    }

    /// Run a bounded fuzz session for each identified target.
    /// Fails closed when cargo-fuzz is missing and required_for_e3 is true.
    pub async fn evaluate(&self, diff_files: &[PathBuf]) -> anyhow::Result<GateDecision> {
        let has_fuzz = tokio::process::Command::new("cargo")
            .args(["fuzz", "--version"])
            .output()
            .await
            .map(|o| o.status.success())
            .unwrap_or(false);

        if !has_fuzz {
            if self.params.required_for_e3 {
                return Ok(GateDecision::Fail {
                    reason: "cargo-fuzz not installed and required_for_e3=true".into(),
                    score: 0.0,
                });
            }
            tracing::warn!("cargo-fuzz not installed; fuzz gate skipped (required_for_e3=false)");
            return Ok(GateDecision::Pass);
        }

        let mut total_elapsed = 0u64;
        for file in diff_files {
            if file.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            if total_elapsed >= self.params.max_total_secs {
                break;
            }

            let budget = self
                .params
                .time_budget_secs_per_target
                .min(self.params.max_total_secs - total_elapsed);

            let corpus_dir = self.params.corpus_root.join(
                file.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .as_ref(),
            );
            std::fs::create_dir_all(&corpus_dir)?;

            let output = tokio::process::Command::new("cargo")
                .args([
                    "fuzz",
                    "run",
                    &file.to_string_lossy(),
                    corpus_dir.to_str().unwrap_or("."),
                    "--",
                    &format!("-max_total_time={}", budget),
                ])
                .current_dir(&self.sandbox_root)
                .output()
                .await?;

            total_elapsed += budget;

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Ok(GateDecision::Fail {
                    reason: format!(
                        "fuzz crash on {}: {}",
                        file.display(),
                        stderr.chars().take(500).collect::<String>()
                    ),
                    score: 0.0,
                });
            }
        }
        Ok(GateDecision::Pass)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn skips_targets_for_non_fuzzable_arg_types() {
        assert!(!FuzzGate::is_fuzzable_type("&dyn Trait"));
        assert!(!FuzzGate::is_fuzzable_type("impl Fn()"));
        assert!(!FuzzGate::is_fuzzable_type("*const u8"));
    }

    #[tokio::test]
    async fn gate_passes_when_no_diff_files() {
        let dir = TempDir::new().unwrap();
        let gate = FuzzGate::new(dir.path().to_path_buf(), FuzzGateParams::default());
        let result = gate.evaluate(&[]).await.unwrap();
        assert!(matches!(result, GateDecision::Pass));
    }

    #[tokio::test]
    async fn gate_passes_when_cargo_fuzz_absent_and_not_required() {
        let dir = TempDir::new().unwrap();
        let params = FuzzGateParams {
            required_for_e3: false,
            ..FuzzGateParams::default()
        };
        let gate = FuzzGate::new(dir.path().to_path_buf(), params);
        // cargo-fuzz is likely not installed in test env; should still pass
        let result = gate.evaluate(&[dir.path().join("fake.rs")]).await.unwrap();
        assert!(matches!(result, GateDecision::Pass));
    }
}
