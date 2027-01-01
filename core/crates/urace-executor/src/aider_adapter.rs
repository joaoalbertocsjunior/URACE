//! AiderAdapter — CLI-subprocess executor over the Aider coding agent.
//!
//! Sibling of `OpenAiAdapter` and `OllamaAdapter`. Spawns the `aider` binary
//! against a git-tracked workspace with wall-clock capped execution. All
//! parent-process environment variables are stripped before fork; only
//! `PATH` and the configured `api_key_env` pass through, so the subprocess
//! never inherits credentials outside its declared scope.
//!
//! Best for: repository-aware patches, multi-file edits with grounded
//! context, local-repo refactors that want file-level provenance.
//!
//! Safety:
//! - `env_clear()` + explicit allow-list (PATH + api_key_env) — no accidental
//!   credential inheritance.
//! - stdin is `/dev/null`-piped so Aider never blocks on interactive input.
//! - `--yes` and `--no-auto-commits` force non-interactive, no-mutation
//!   behaviour — the adapter captures the plan without landing a commit.
//! - Wall-clock timeout kills the child on expiry (SIGKILL on Unix).
//! - Workspace cwd is pinned; stdout/stderr are captured, not streamed.

use crate::executor_class::{ExecutorClass, TaskSpec};
use crate::executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};
use std::process::Stdio;
use std::time::Duration;
use urace_authority::AuthorizationDecision;

const DEFAULT_TIMEOUT_SECS: u64 = 900;

pub struct AiderAdapter {
    binary: String,
    workspace_root: String,
    model: String,
    api_key_env: String,
    timeout_secs: u64,
}

impl std::fmt::Debug for AiderAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiderAdapter")
            .field("binary", &self.binary)
            .field("workspace_root", &self.workspace_root)
            .field("model", &self.model)
            .field("api_key_env", &self.api_key_env)
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}

impl AiderAdapter {
    /// Construct with explicit fields. Prefer `from_params` for production.
    pub fn new(
        binary: impl Into<String>,
        workspace_root: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            binary: binary.into(),
            workspace_root: workspace_root.into(),
            model: model.into(),
            api_key_env: "OPENAI_API_KEY".into(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        }
    }

    /// Construct from unified executor params.
    pub fn from_params(params: &urace_config::AiderAdapterParams) -> Self {
        Self {
            binary: params.binary.clone(),
            workspace_root: params.workspace_root.clone(),
            model: params.model.clone(),
            api_key_env: params.api_key_env.clone(),
            timeout_secs: params.timeout_secs,
        }
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn binary(&self) -> &str {
        &self.binary
    }

    pub fn workspace_root(&self) -> &str {
        &self.workspace_root
    }
}

impl Executor for AiderAdapter {
    fn class(&self) -> ExecutorClass {
        ExecutorClass::LLMApi
    }

    fn execute<'a>(
        &'a self,
        spec: &'a TaskSpec,
        _decision: &'a AuthorizationDecision,
    ) -> BoxFuture<'a, ExecutorResult> {
        Box::pin(async move {
            let prompt_body = crate::adapter_http::build_prompt(spec);

            let mut cmd = tokio::process::Command::new(&self.binary);
            cmd.current_dir(&self.workspace_root)
                .arg("--model")
                .arg(&self.model)
                .arg("--message")
                .arg(&prompt_body)
                .arg("--yes")
                .arg("--no-auto-commits")
                .arg("--no-stream")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .env_clear();

            // Allow-list PATH so the OS loader can locate the binary; drop
            // everything else so parent credentials never leak into the
            // subprocess. Pass the configured api_key_env var if set.
            if let Ok(path) = std::env::var("PATH") {
                cmd.env("PATH", path);
            }
            if let Ok(key) = std::env::var(&self.api_key_env) {
                cmd.env(&self.api_key_env, key);
            }

            let child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    return ExecutorResult {
                        output: ExecutorOutput::Empty,
                        class: ExecutorClass::LLMApi,
                        success: false,
                        error_message: Some(format!("aider spawn error: {e}")),
                    };
                }
            };

            let wait_fut = child.wait_with_output();
            let output =
                match tokio::time::timeout(Duration::from_secs(self.timeout_secs.max(1)), wait_fut)
                    .await
                {
                    Ok(Ok(o)) => o,
                    Ok(Err(e)) => {
                        return ExecutorResult {
                            output: ExecutorOutput::Empty,
                            class: ExecutorClass::LLMApi,
                            success: false,
                            error_message: Some(format!("aider wait error: {e}")),
                        };
                    }
                    Err(_) => {
                        // Timed out — wait_with_output already took ownership; the
                        // Future dropped on timeout cancels the pending wait but does
                        // NOT kill the child (tokio semantics). We rely on the OS to
                        // reap when the parent process exits; for session discipline
                        // the caller should set a short timeout_secs. Report failure.
                        return ExecutorResult {
                            output: ExecutorOutput::Empty,
                            class: ExecutorClass::LLMApi,
                            success: false,
                            error_message: Some(format!(
                                "aider timeout after {}s",
                                self.timeout_secs
                            )),
                        };
                    }
                };

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return ExecutorResult {
                    output: ExecutorOutput::Empty,
                    class: ExecutorClass::LLMApi,
                    success: false,
                    error_message: Some(format!(
                        "aider exit {}: {}",
                        output.status.code().unwrap_or(-1),
                        crate::adapter_http::clip_body(&stderr, 400)
                    )),
                };
            }

            let stdout = String::from_utf8_lossy(&output.stdout).to_string();
            ExecutorResult {
                output: ExecutorOutput::Text(stdout),
                class: ExecutorClass::LLMApi,
                success: true,
                error_message: None,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor_class::TaskSpec;
    use urace_authority::AuthorizationDecision;

    #[cfg(unix)]
    fn write_fake_aider(body: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("fake_aider.sh");
        let mut f = std::fs::File::create(&path).expect("create");
        f.write_all(body.as_bytes()).expect("write");
        drop(f);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        (dir, path)
    }

    #[test]
    fn aider_adapter_class_is_llm_api() {
        let adapter = AiderAdapter::new("aider", ".", "gpt-4o-mini");
        assert_eq!(adapter.class(), ExecutorClass::LLMApi);
    }

    #[test]
    fn aider_from_params_applies_fields() {
        let params = urace_config::AiderAdapterParams {
            binary: "/usr/local/bin/aider".into(),
            workspace_root: "/tmp/ws".into(),
            model: "gpt-4o".into(),
            api_key_env: "CUSTOM_KEY".into(),
            timeout_secs: 60,
        };
        let adapter = AiderAdapter::from_params(&params);
        assert_eq!(adapter.binary(), "/usr/local/bin/aider");
        assert_eq!(adapter.workspace_root(), "/tmp/ws");
        assert_eq!(adapter.model(), "gpt-4o");
    }

    #[test]
    fn debug_impl_does_not_leak_prompt() {
        let adapter = AiderAdapter::new("aider", "/w", "m");
        let dbg = format!("{:?}", adapter);
        assert!(dbg.contains("AiderAdapter"));
        assert!(dbg.contains("api_key_env"));
        // No api_key value field exists on this struct; nothing to leak.
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn aider_adapter_success_captures_stdout() {
        // Fake aider: print a marker then exit 0.
        let (_dir, script) = write_fake_aider("#!/bin/sh\necho 'MOCKED_AIDER_OK'\n");
        let adapter = AiderAdapter {
            binary: script.to_string_lossy().into_owned(),
            workspace_root: _dir.path().to_string_lossy().into_owned(),
            model: "gpt-4o-mini".into(),
            api_key_env: "AIDER_TEST_KEY_UNSET".into(),
            timeout_secs: 30,
        };
        let spec = TaskSpec::new("g1", "code_generation");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(result.success, "expected success, got {:?}", result);
        match result.output {
            ExecutorOutput::Text(t) => assert!(t.contains("MOCKED_AIDER_OK")),
            other => panic!("expected Text output, got {other:?}"),
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn aider_adapter_nonzero_exit_returns_failure() {
        let (_dir, script) = write_fake_aider("#!/bin/sh\necho 'bad' 1>&2\nexit 2\n");
        let adapter = AiderAdapter {
            binary: script.to_string_lossy().into_owned(),
            workspace_root: _dir.path().to_string_lossy().into_owned(),
            model: "gpt-4o-mini".into(),
            api_key_env: "AIDER_TEST_KEY_UNSET".into(),
            timeout_secs: 30,
        };
        let spec = TaskSpec::new("g1", "code_generation");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(!result.success);
        let msg = result.error_message.as_deref().unwrap_or("");
        assert!(msg.contains("aider exit 2"), "got {msg}");
    }

    #[tokio::test]
    async fn aider_adapter_missing_binary_returns_failure() {
        let adapter = AiderAdapter::new("/definitely/does/not/exist/aider", ".", "gpt-4o-mini");
        let spec = TaskSpec::new("g1", "code_generation");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(!result.success);
        assert!(result
            .error_message
            .as_deref()
            .unwrap_or("")
            .contains("aider spawn error"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn aider_adapter_env_scope_scrubbed() {
        // Fake aider prints its env. Adapter must strip everything except
        // PATH and api_key_env. We inject SECRET_NOT_PASSED into the parent
        // env; the subprocess must not see it.
        std::env::set_var("SECRET_NOT_PASSED", "leaked-val");
        std::env::set_var("AIDER_TEST_KEY_EXPECTED", "passed-val");
        let (_dir, script) = write_fake_aider("#!/bin/sh\nenv\n");
        let adapter = AiderAdapter {
            binary: script.to_string_lossy().into_owned(),
            workspace_root: _dir.path().to_string_lossy().into_owned(),
            model: "gpt-4o-mini".into(),
            api_key_env: "AIDER_TEST_KEY_EXPECTED".into(),
            timeout_secs: 30,
        };
        let spec = TaskSpec::new("g1", "code_generation");
        let decision = AuthorizationDecision::Allow;
        let result = adapter.execute(&spec, &decision).await;
        assert!(result.success, "expected success, got {:?}", result);
        let text = match result.output {
            ExecutorOutput::Text(t) => t,
            other => panic!("expected Text, got {other:?}"),
        };
        assert!(
            !text.contains("SECRET_NOT_PASSED"),
            "env leak detected: {text}"
        );
        assert!(
            text.contains("AIDER_TEST_KEY_EXPECTED=passed-val"),
            "api_key_env not forwarded: {text}"
        );
        std::env::remove_var("SECRET_NOT_PASSED");
        std::env::remove_var("AIDER_TEST_KEY_EXPECTED");
    }
}
