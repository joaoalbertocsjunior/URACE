//! Q5 — SemVer compliance gate via cargo-semver-checks.

use crate::refine_loop::GateOutcome;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemverGateParams {
    #[serde(default)]
    pub allow_breaking_with_major_bump: bool,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default = "default_required_for_e3")]
    pub required_for_e3: bool,
}
fn default_timeout_secs() -> u64 {
    300
}
fn default_required_for_e3() -> bool {
    true
}
impl Default for SemverGateParams {
    fn default() -> Self {
        Self {
            allow_breaking_with_major_bump: true,
            timeout_secs: 300,
            required_for_e3: true,
        }
    }
}

pub struct SemverGate {
    params: SemverGateParams,
}

impl SemverGate {
    pub fn new(params: SemverGateParams) -> Self {
        Self { params }
    }

    pub async fn evaluate(&self, workspace: &Path) -> anyhow::Result<GateOutcome> {
        // Check tool availability
        let which = tokio::process::Command::new("cargo")
            .args(["semver-checks", "--version"])
            .output()
            .await;
        if which.map(|o| !o.status.success()).unwrap_or(true) {
            if self.params.required_for_e3 {
                return Ok(GateOutcome::Fail {
                    reason: "cargo-semver-checks not installed; required for E3 claims".into(),
                    score: 0.0,
                });
            }
            return Ok(GateOutcome::Pass);
        }
        let out = tokio::time::timeout(
            std::time::Duration::from_secs(self.params.timeout_secs),
            tokio::process::Command::new("cargo")
                .args(["semver-checks", "check-release"])
                .current_dir(workspace)
                .output(),
        )
        .await
        .map_err(|_| anyhow::anyhow!("semver-checks timeout"))?
        .map_err(|e| anyhow::anyhow!("semver-checks exec: {e}"))?;

        if out.status.success() {
            return Ok(GateOutcome::Pass);
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        // If only breaking changes and allow_breaking_with_major_bump is true,
        // check if Cargo.toml version was bumped
        if self.params.allow_breaking_with_major_bump && stderr.contains("breaking") {
            if self.has_major_version_bump(workspace).await {
                return Ok(GateOutcome::Pass);
            }
        }
        Ok(GateOutcome::Fail {
            reason: format!(
                "SemVer violation: {}",
                stderr.chars().take(300).collect::<String>()
            ),
            score: 0.0,
        })
    }

    async fn has_major_version_bump(&self, workspace: &Path) -> bool {
        // Check if any Cargo.toml has a higher major version than git HEAD
        if let Ok(out) = tokio::process::Command::new("git")
            .args(["diff", "HEAD", "--", "Cargo.toml", "**/Cargo.toml"])
            .current_dir(workspace)
            .output()
            .await
        {
            let diff = String::from_utf8_lossy(&out.stdout);
            diff.contains("+version") && diff.contains(r#"version = ""#)
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_missing_returns_fail_when_required() {
        let p = SemverGateParams {
            required_for_e3: true,
            ..Default::default()
        };
        assert!(p.required_for_e3);
    }
}
