//! A10 — Debugger tool (gdb/lldb) for executor use.

use std::path::Path;
use std::process::{Command, Stdio};
use urace_authority::AuthorizationDecision;
use super::{require_allow, ToolKind};

#[derive(Debug)]
pub struct DebuggerOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
}

#[derive(Debug, thiserror::Error)]
pub enum DebuggerError {
    #[error("authority denied: {0}")]
    AuthDenied(String),
    #[error("debugger invocation failed: {0}")]
    Invocation(String),
}

/// GDB/LLDB scriptable debugger tool.
pub struct DebuggerTool;

impl DebuggerTool {
    /// Run a GDB batch script inside `sandbox_root`.
    ///
    /// `script_path` must be relative to `sandbox_root`.
    pub fn run_gdb_script(
        &self,
        sandbox_root: &Path,
        script_path: &Path,
        decision: &AuthorizationDecision,
    ) -> Result<DebuggerOutput, DebuggerError> {
        require_allow(decision, ToolKind::Debugger)
            .map_err(DebuggerError::AuthDenied)?;

        let out = Command::new("gdb")
            .args(["-batch", "-x", script_path.to_str().unwrap_or("")])
            .current_dir(sandbox_root)
            .env_clear()
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| DebuggerError::Invocation(e.to_string()))?;

        Ok(DebuggerOutput {
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            exit_code: out.status.code(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use urace_authority::AuthorizationDecision;

    #[test]
    fn denied_decision_returns_error() {
        let tool = DebuggerTool;
        let result = tool.run_gdb_script(
            Path::new("/tmp"),
            Path::new("test.gdb"),
            &AuthorizationDecision::Deny("not allowed".into()),
        );
        assert!(result.is_err());
        assert!(matches!(result.unwrap_err(), DebuggerError::AuthDenied(_)));
    }
}
