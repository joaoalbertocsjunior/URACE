//! Native fallback executor — runs tasks locally when OpenHands is unavailable.
//!
//! Executes a shell command for the task and captures stdout/stderr.
//! Used as a last resort when the OpenHands executor returns a connectivity error.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeResult {
    pub task_id: String,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub success: bool,
}

/// A task description for the native executor.
#[derive(Debug, Clone)]
pub struct NativeTask {
    pub task_id: String,
    /// Shell command to execute (run via sh -c).
    pub command: String,
    /// Working directory (None = inherit).
    pub working_dir: Option<std::path::PathBuf>,
    /// Timeout in seconds (advisory; default: 60).
    pub timeout_secs: u64,
}

pub struct NativeFallbackExecutor;

impl NativeFallbackExecutor {
    /// Run a native task. Returns NativeResult. Never panics.
    pub fn execute(task: &NativeTask) -> NativeResult {
        use std::process::{Command, Stdio};

        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(&task.command)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());

        if let Some(ref dir) = task.working_dir {
            cmd.current_dir(dir);
        }

        match cmd.output() {
            Ok(output) => {
                let exit_code = output.status.code().unwrap_or(1);
                NativeResult {
                    task_id: task.task_id.clone(),
                    exit_code,
                    stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
                    success: output.status.success(),
                }
            }
            Err(e) => NativeResult {
                task_id: task.task_id.clone(),
                exit_code: 1,
                stdout: String::new(),
                stderr: format!("failed to spawn command: {e}"),
                success: false,
            },
        }
    }

    /// Returns true if OpenHands is unavailable (env OPENHANDS_URL not set or empty).
    pub fn should_fallback() -> bool {
        std::env::var("OPENHANDS_URL")
            .map(|v| v.is_empty())
            .unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execute_echo_command() {
        let task = NativeTask {
            task_id: "t1".into(),
            command: "echo hello".into(),
            working_dir: None,
            timeout_secs: 10,
        };
        let result = NativeFallbackExecutor::execute(&task);
        assert!(result.success);
        assert_eq!(result.exit_code, 0);
        assert!(result.stdout.contains("hello"));
    }

    #[test]
    fn execute_captures_exit_code_one() {
        let task = NativeTask {
            task_id: "t2".into(),
            command: "exit 1".into(),
            working_dir: None,
            timeout_secs: 10,
        };
        let result = NativeFallbackExecutor::execute(&task);
        assert!(!result.success);
        assert_eq!(result.exit_code, 1);
    }
}
