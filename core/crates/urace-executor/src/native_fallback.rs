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
    /// Preferred executable and arguments; executed directly without a shell.
    pub argv: Vec<String>,
    /// Deprecated single-string executable fallback. Shell metacharacters are removed.
    #[deprecated(note = "use argv to pass executable and arguments separately")]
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

        let argv = if task.argv.is_empty() {
            let cleaned: String = task
                .command
                .chars()
                .filter(|c| !"|;&`$()<>\\".contains(*c))
                .collect();
            vec![cleaned]
        } else {
            task.argv.clone()
        };
        if argv.is_empty() {
            return NativeResult {
                task_id: task.task_id.clone(),
                exit_code: 1,
                stdout: String::new(),
                stderr: "empty command".into(),
                success: false,
            };
        }
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..])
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

    #[allow(deprecated)]
    #[test]
    fn execute_echo_command() {
        let task = NativeTask {
            task_id: "t1".into(),
            argv: vec!["echo".into(), "hello".into()],
            command: String::new(),
            working_dir: None,
            timeout_secs: 10,
        };
        let result = NativeFallbackExecutor::execute(&task);
        assert!(result.success);
        assert_eq!(result.exit_code, 0);
        assert!(result.stdout.contains("hello"));
    }

    #[test]
    fn injection_fix_argv_uses_arg_array_not_shell() {
        let task = NativeTask {
            task_id: "injection_fix".into(),
            argv: vec!["echo".into(), "safe".into()],
            command: String::new(),
            working_dir: None,
            timeout_secs: 10,
        };
        let result = NativeFallbackExecutor::execute(&task);
        assert!(result.success);
    }

    #[allow(deprecated)]
    #[allow(deprecated)]
    #[test]
    fn injection_attempt_does_not_execute_shell_metacharacters() {
        let probe =
            std::env::temp_dir().join(format!("urace-injection-probe-{}", std::process::id()));
        let _ = std::fs::remove_file(&probe);
        let task = NativeTask {
            task_id: "injection".into(),
            argv: vec![],
            command: format!("touch {} ; touch {}", probe.display(), probe.display()),
            working_dir: None,
            timeout_secs: 10,
        };
        let _ = NativeFallbackExecutor::execute(&task);
        assert!(!probe.exists());
    }

    #[test]
    fn execute_captures_exit_code_one() {
        let task = NativeTask {
            task_id: "t2".into(),
            argv: vec!["false".into()],
            command: String::new(),
            working_dir: None,
            timeout_secs: 10,
        };
        let result = NativeFallbackExecutor::execute(&task);
        assert!(!result.success);
        assert_eq!(result.exit_code, 1);
    }
}
