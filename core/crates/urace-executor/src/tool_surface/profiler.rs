//! A10 — Profiler tool (cargo flamegraph / perf) for executor use.

use super::{require_allow, ToolKind};
use std::path::Path;
use std::process::{Command, Stdio};
use urace_authority::AuthorizationDecision;

#[derive(Debug)]
pub struct ProfilerOutput {
    pub report: String,
    pub flamegraph_path: Option<std::path::PathBuf>,
    pub exit_code: Option<i32>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProfilerError {
    #[error("authority denied: {0}")]
    AuthDenied(String),
    #[error("profiler invocation failed: {0}")]
    Invocation(String),
}

/// cargo-flamegraph / perf profiler tool.
pub struct ProfilerTool;

impl ProfilerTool {
    /// Run `cargo flamegraph` inside `sandbox_root`, producing a flamegraph SVG.
    pub fn run_flamegraph(
        &self,
        sandbox_root: &Path,
        binary: &str,
        decision: &AuthorizationDecision,
    ) -> Result<ProfilerOutput, ProfilerError> {
        require_allow(decision, ToolKind::Profiler).map_err(ProfilerError::AuthDenied)?;

        let out = Command::new("cargo")
            .args(["flamegraph", "--bin", binary, "--output", "flamegraph.svg"])
            .current_dir(sandbox_root)
            .env_clear()
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| ProfilerError::Invocation(e.to_string()))?;

        let flamegraph_path = sandbox_root.join("flamegraph.svg");
        let fg_path = if flamegraph_path.exists() {
            Some(flamegraph_path)
        } else {
            None
        };

        Ok(ProfilerOutput {
            report: String::from_utf8_lossy(&out.stderr).into_owned(),
            flamegraph_path: fg_path,
            exit_code: out.status.code(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_authority::AuthorizationDecision;

    #[test]
    fn denied_returns_error() {
        let tool = ProfilerTool;
        let res = tool.run_flamegraph(
            Path::new("/tmp"),
            "urace",
            &AuthorizationDecision::Deny("no".into()),
        );
        assert!(matches!(res.unwrap_err(), ProfilerError::AuthDenied(_)));
    }
}
