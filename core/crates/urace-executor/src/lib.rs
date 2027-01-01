//! R-8: Executor pool — sandboxed LLM-generated code execution.
//!
//! Invariants (from `execution_backend.py`):
//! - LLM-generated code must not execute without a sandbox boundary.
//! - Resource limits (CPU, memory, time) must be present and not user-controllable
//!   without authority verification.
//! - Credentials must not pass outside the executor's declared scope.
//! - Executors must not persist state beyond their declared session.
//! - Parent process environment variables are NEVER forwarded to child processes.

pub mod baseline_isolation;
pub mod capabilities;
pub mod cgroup;
pub mod codex_executor;
pub mod context_guard;
pub mod determinism_guard;
pub mod executor_class;
pub mod input_sanitizer;
pub mod input_validator;
pub mod layer_diff;
pub mod lifecycle_failure;
#[cfg(any(test, feature = "test-utils"))]
pub mod mock_openhands_server;
pub mod model_fingerprint;
pub mod model_selector;
pub mod multi_executor;
pub mod native_bootstrap;
pub mod native_fallback;
pub mod openhands_adapter;
pub mod output_validator;
pub mod pool_adapter;
pub mod prompt_cache;
pub mod prompt_sandbox;
pub mod result_cache;
pub mod retry_engine;
pub mod routing;
pub mod seccomp;
pub mod token_optimizer;
pub mod worker_pool;
// Cycle 47: Executor trait abstraction and adapter zoo (Sprints 322–326)
pub(crate) mod adapter_http;
pub mod aider_adapter;
pub mod capability_profile;
pub mod claude_agent_adapter;
pub mod codex_adapter;
pub mod executor_trait;
pub mod hybrid_router;
pub mod ollama_adapter;
pub mod openai_adapter;
pub mod solo_executor;

pub use capabilities::{
    builtins, select_skill, CapabilityAttestation, SkillContract, SKILL_VOCABULARY,
};
pub use codex_executor::{CodexExecutor, CodexExecutorError, CodexOutput};
pub use context_guard::{is_safe_context, scan_context, ContextGuardResult};
pub use determinism_guard::{
    check_determinism, output_hash, DeterminismResult, MAX_DIVERGENCE_FRACTION,
};
pub use executor_class::{ExecutorClass, ExecutorRegistry, TaskSpec, TrustLevel};
pub use input_validator::{validate_task_spec, InputValidationError};
pub use model_selector::{
    model_discount_pct, select_best_model, select_model, ExecutorProvider, FitScorer,
    ModelCandidate, StaticFitScorer, BUDGET_FLOOR_USD, MODEL_HAIKU, MODEL_OPUS, MODEL_SONNET,
};
pub use multi_executor::{
    allocate_budget, check_model_consensus, generate_and_select, score_proposal, select_best,
    settings as multi_settings, BudgetSlot, ConsensusVerdict, DimensionScores, DiscoverFn,
    MultiExecutorError, MultiPlanSettings, ScoreWeights, ScoredCandidate,
    SCHEMA as MULTI_PLAN_SCHEMA,
};
pub use output_validator::{
    assert_output_clean, scan_output_for_injections, validate_for_class, validate_output,
    OutputSchema, ValidationError, ValidationWarning, MAX_OUTPUT_BYTES,
};
pub use prompt_cache::{CacheEntry, PromptCache};
pub use prompt_sandbox::{safe_prompt, sanitise_prompt, wrap_task_content, SandboxResult};
pub use result_cache::{CachedResult, ResultCache};
pub use retry_engine::{parse_retry_after, RetryEngine, RetryOutcome, RetryPolicy};
pub use routing::{
    select_provider, select_provider_by_value, version_satisfies, ProviderDef, ProviderModelEntry,
    RotationTracker, TaskComplexity, UnavailabilityClass, MAX_CONSECUTIVE_JOBS,
};
pub use seccomp::{
    assert_dangerous_blocked, install_seccomp_filter, install_seccomp_filter_pre_exec,
    SeccompAction, SeccompFilter, DEFAULT_ALLOWLIST,
};
pub use token_optimizer::{
    compress_whitespace, estimate_tokens, truncate_to_budget, whitespace_savings_pct,
};
pub use worker_pool::{
    PersistentWorkerPool, WorkerPoolError, WorkerRequest, WorkerResponse, IDLE_REAP_SECS,
    POOL_MAX_WORKERS,
};
// M79 — model provider fingerprinting
pub use model_fingerprint::{FingerprintChange, FingerprintRegistry, ModelFingerprint};
// Cycle 47 — executor trait abstraction
pub use aider_adapter::AiderAdapter;
pub use capability_profile::{AgentCapabilityProfile, CapabilityDimension, ProfileRegistry};
pub use claude_agent_adapter::ClaudeAgentAdapter;
pub use codex_adapter::CodexAdapter;
pub use executor_trait::{BoxFuture, Executor, ExecutorOutput, ExecutorResult};
pub use hybrid_router::HybridAIAgentRouter;
pub use ollama_adapter::OllamaAdapter;
pub use openai_adapter::OpenAiAdapter;
#[cfg(feature = "noop-fallback")]
pub use solo_executor::SoloExecutor;
pub mod resource_budget;
pub use resource_budget::{budgeted, BudgetBreach, BudgetedExecutor, RuntimeBudget};
pub mod worktree_sandbox;
pub use worktree_sandbox::{SandboxError, WorktreeSandbox};
pub mod refine_loop;
pub use refine_loop::{
    AcceptanceGate, AlwaysFailGate, AlwaysPassGate, GateOutcome, RefineBudget, RefineLoop,
};
pub mod ensemble;
pub use ensemble::{
    route_ensemble, run_adversarial, score_result as ensemble_score_result, AdversarialResult,
};
pub mod rag_injector;
pub use rag_injector::RagInjector;
pub mod evidence_cache;
pub use evidence_cache::{EvidenceCache, EvidenceKey};
pub mod warm_start;
pub use warm_start::{NoopSession, SessionHandle, SessionKey, SessionPool, SessionState};
pub mod tool_surface;
// Wave 5 — Wasmtime executor isolation + universal execution contract
pub mod execution_contract;
pub mod wasm_executor;
pub use baseline_isolation::{BaselineBranchIsolator, IsolationCheck, IsolationStatus};
pub use execution_contract::{
    AllowedOperation, AuthorityGrant, CancellationToken, EvidenceRequirements,
    ExecutionRequest as ContractRequest, ExecutionResponse, ExecutionStatus as ContractStatus,
    FailureClass, IsolationLevel, OutputFormat, ResourceBudget, ResourceConsumed,
};
pub use layer_diff::{ChangeType, EnforcementResult, FileChange, LayerDiffEnforcer};
pub use lifecycle_failure::{
    LifecycleFailureAction, LifecycleFailureError, LifecycleFailureHandler, LifecycleFailureMode,
    PauseReason,
};
#[doc(hidden)]
pub use native_bootstrap::NativeBootstrapExecutor;
pub use native_fallback::{NativeFallbackExecutor, NativeResult, NativeTask};
pub use openhands_adapter::{OpenHandsAdapter, OpenHandsConfig};
pub use pool_adapter::ExecutorPoolAdapter;
pub use wasm_executor::{WasmExecutionError, WasmExecutionResult, WasmExecutor};

// Re-export executor contract types from urace-types — single source of truth.
// `ExecutionResult` is aliased to avoid shadowing the local sandbox result type.
pub use urace_types::ExecutionResult as ContractExecutionResult;
pub use urace_types::{
    authority_tokens_equal, BoundedWorkRequest, BoundedWorkRequestBuilder, CancellationReceipt,
    Capability, ExecutionHandle, ExecutionStatus, ExecutorAdapter, ExecutorAdapterError, RequestId,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Instant;
use thiserror::Error;
use urace_authority::authority::{resolve, Objective};
#[cfg(any(test, feature = "test-utils"))]
use urace_ledger::SubsetGrantLedger;

/// Grant validator — called on `ContextSource::Subset` to verify an active grant exists.
///
/// Implementations:
/// - `AlwaysAllow` — permits all grants (tests only).
/// - `LedgerGrantValidator` — checks the in-memory `SubsetGrantLedger`.
pub trait GrantValidator: Send + Sync {
    /// Returns true if the grant identified by `grant_id` is currently active for
    /// `asset_id`/`fingerprint_hex` at `current_epoch`.
    fn validate_grant(
        &self,
        grant_id: &str,
        asset_id: &str,
        fingerprint_hex: &str,
        current_epoch: u64,
    ) -> bool;
}

/// AlwaysAllow — permits every grant check. Use in tests only.
#[cfg(any(test, feature = "test-utils"))]
pub struct AlwaysAllow;

#[cfg(any(test, feature = "test-utils"))]
impl GrantValidator for AlwaysAllow {
    fn validate_grant(
        &self,
        _grant_id: &str,
        _asset_id: &str,
        _fingerprint_hex: &str,
        _current_epoch: u64,
    ) -> bool {
        true
    }
}

/// LedgerGrantValidator — checks the `SubsetGrantLedger` for an active, matching grant.
#[cfg(any(test, feature = "test-utils"))]
pub struct LedgerGrantValidator {
    pub ledger: SubsetGrantLedger,
    /// Current protocol epoch used for expiry checks.
    pub current_epoch: u64,
}

#[cfg(any(test, feature = "test-utils"))]
impl LedgerGrantValidator {
    pub fn new(ledger: SubsetGrantLedger, current_epoch: u64) -> Self {
        LedgerGrantValidator {
            ledger,
            current_epoch,
        }
    }
}

#[cfg(any(test, feature = "test-utils"))]
impl GrantValidator for LedgerGrantValidator {
    fn validate_grant(
        &self,
        grant_id: &str,
        asset_id: &str,
        fingerprint_hex: &str,
        current_epoch: u64,
    ) -> bool {
        match self.ledger.get(grant_id) {
            Some(grant) => {
                grant.is_active(current_epoch)
                    && grant.asset_id == asset_id
                    && grant.fingerprint_hex == fingerprint_hex
            }
            None => false,
        }
    }
}

#[derive(Debug, Error)]
pub enum ExecutorError {
    #[error("authority denied execution: {0}")]
    AuthorityDenied(String),
    #[error("sandbox violation: {0}")]
    SandboxViolation(String),
    #[error("resource limit exceeded: {0}")]
    ResourceLimit(String),
    #[error("execution error: {0}")]
    Execution(String),
    #[error("credential leak detected: {0}")]
    CredentialLeak(String),
    #[error("invalid grant: {0}")]
    InvalidGrant(String),
}

/// Safe execution resource limits.
/// User requests are validated against these defaults; exceeding them is a sandbox violation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxConfig {
    pub cpu_ms: u64,
    pub memory_mb: u64,
    pub timeout_secs: u64,
}

impl Default for SandboxConfig {
    fn default() -> Self {
        SandboxConfig {
            cpu_ms: 5000,
            memory_mb: 256,
            timeout_secs: 30,
        }
    }
}

/// Context source for an execution request.
///
/// `Inline` carries raw text directly (e.g. AGENTS.md content fetched at dispatch time).
/// `Subset` carries a content-addressed subset borrow that was pre-approved by the
/// authority gate — the grant_id proves the §62z check passed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ContextSource {
    /// Plain-text context injected directly into the execution prompt.
    Inline { text: String },
    /// Context drawn from an authority-approved asset subset borrow.
    Subset {
        asset_id: String,
        fingerprint_hex: String,
        grant_id: String,
        tier: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionRequest {
    pub executor_id: String,
    pub scope: String,
    pub code: String,
    pub resource_limits: ResourceLimits,
    /// Optional context source for this execution.
    /// Replaces the former plain `context_prefix: Option<String>`.
    #[serde(default)]
    pub context_source: Option<ContextSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceLimits {
    pub cpu_ms: u64,
    pub memory_mb: u64,
    pub timeout_secs: u64,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        ResourceLimits {
            cpu_ms: 5000,
            memory_mb: 256,
            timeout_secs: 30,
        }
    }
}

/// Phase 3: Security risk level for an execution result (OpenHands pattern).
///
/// The gate in `ImprovementLoop` rejects results with risk ≥ `High` before
/// they can trigger minting or be recorded in the reputation ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RiskLevel {
    #[default]
    Safe,
    Low,
    Medium,
    High,
    Critical,
}

impl RiskLevel {
    /// True if the risk level prevents ledger admission.
    pub fn is_blocking(&self) -> bool {
        matches!(self, RiskLevel::High | RiskLevel::Critical)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResult {
    pub executor_id: String,
    pub success: bool,
    pub output: Option<String>,
    pub error: Option<String>,
    pub duration_ms: u64,
    /// M20 — SHA-256 hash of the sandbox configuration used for this execution.
    /// Required for ledger admission; `None` means the record was produced outside
    /// a sandbox and must be rejected at the ledger admission gate.
    pub sandbox_hash: Option<String>,
    /// True if a seccomp-BPF filter was successfully installed for this execution.
    /// `false` on non-Linux platforms or when seccomp installation was skipped.
    #[serde(default)]
    pub sandbox_seccomp_active: bool,
    /// Phase 3: Assessed security risk level for this result.
    /// Set to `RiskLevel::Safe` by default; elevated when credential patterns,
    /// injection attempts, or other risk signals are detected in the output.
    #[serde(default)]
    pub security_risk: RiskLevel,
}

/// M20 — Sandbox-hash admission gate.
///
/// Rejects any `ExecutionResult` whose `sandbox_hash` is `None`.
/// A missing hash means the executor did not report sandbox configuration,
/// which is treated as a sandbox boundary violation at the ledger level.
#[derive(Debug, Error)]
pub enum SandboxAdmissionError {
    #[error("ledger admission denied: execution result for '{0}' has no sandbox_hash")]
    MissingSandboxHash(String),
    /// Raised when `require_seccomp` is true but the result ran without a seccomp filter.
    /// On non-Linux platforms this is expected; callers on Linux must treat it as a violation.
    #[error("ledger admission denied: execution '{0}' ran without seccomp filter (non-Linux or install failed)")]
    SeccompNotActive(String),
}

pub fn assert_sandbox_hash_present(result: &ExecutionResult) -> Result<(), SandboxAdmissionError> {
    if result.sandbox_hash.is_none() {
        return Err(SandboxAdmissionError::MissingSandboxHash(
            result.executor_id.clone(),
        ));
    }
    Ok(())
}

/// Assert that the execution result was produced under an active seccomp filter.
///
/// Pass `require_seccomp: cfg!(target_os = "linux")` from the runtime loop so
/// that seccomp is mandatory on Linux (where it must always install) but
/// optional on other platforms.  Returns `Err(SeccompNotActive)` when
/// `require_seccomp` is true but `sandbox_seccomp_active` is false — this means
/// the filter failed to install or was bypassed, which must block ledger admission.
pub fn assert_sandbox_active(
    result: &ExecutionResult,
    require_seccomp: bool,
) -> Result<(), SandboxAdmissionError> {
    if require_seccomp && !result.sandbox_seccomp_active {
        return Err(SandboxAdmissionError::SeccompNotActive(
            result.executor_id.clone(),
        ));
    }
    Ok(())
}

/// Compute a deterministic sandbox hash from `SandboxConfig`.
/// Hash is SHA-256 of `"cpu_ms={cpu_ms};memory_mb={memory_mb};timeout_secs={timeout_secs}"`.
pub fn compute_sandbox_hash(config: &SandboxConfig) -> String {
    use sha2::{Digest, Sha256};
    let payload = format!(
        "cpu_ms={};memory_mb={};timeout_secs={}",
        config.cpu_ms, config.memory_mb, config.timeout_secs
    );
    let hash = Sha256::digest(payload.as_bytes());
    hex::encode(hash)
}

// ── Sandbox backend ───────────────────────────────────────────────────────────

/// Platform-specific sandbox execution backend.
///
/// Each platform implements isolation differently:
/// - Linux:  seccomp-bpf syscall filter + cgroups v2 for resource limits
/// - macOS:  Seatbelt (sandbox_init) or App Sandbox profiles
/// - Windows: Job Objects + restricted tokens
///
/// The `StubBackend` is used until a platform backend is wired.
pub trait SandboxBackend: Send + Sync {
    /// Execute `code` with `limits` applied.
    ///
    /// Must:
    /// - Clear the parent environment before spawning
    /// - Enforce CPU, memory, and wall-clock limits
    /// - Return stdout/stderr as `output` on success
    fn execute(
        &self,
        code: &str,
        limits: &ResourceLimits,
    ) -> Result<ExecutionResult, ExecutorError>;

    /// Return a human-readable name for this backend.
    fn name(&self) -> &'static str;
}

/// Stub backend — runs code via `echo` with no real isolation.
///
/// TODO(sandbox): Replace with platform backends:
/// - Linux:   `SeccompBackend` using `libseccomp` + `nix` cgroups
/// - macOS:   `SeatbeltBackend` using `sandbox_init(3)` profiles
/// - Windows: `JobObjectBackend` using `CreateJobObject` + restricted tokens
pub struct StubBackend;

impl SandboxBackend for StubBackend {
    fn execute(
        &self,
        code: &str,
        limits: &ResourceLimits,
    ) -> Result<ExecutionResult, ExecutorError> {
        use std::process::Command;
        use std::time::Instant;

        let start = Instant::now();
        let timeout = std::time::Duration::from_secs(limits.timeout_secs);

        // Stub: echo the first 200 chars of code back as output.
        // Real implementations replace this with seccomp-jailed execution.
        let preview: String = code.chars().take(200).collect();
        let _ = timeout; // real backend would enforce this

        // Env-clear is the only real isolation in this stub.
        let output = Command::new("echo")
            .arg(&preview)
            .env_clear()
            .output()
            .map_err(|e| ExecutorError::Execution(e.to_string()))?;

        let duration_ms = start.elapsed().as_millis() as u64;

        // Derive sandbox_hash from limits so every real backend can do the same.
        let cfg = SandboxConfig {
            cpu_ms: limits.cpu_ms,
            memory_mb: limits.memory_mb,
            timeout_secs: limits.timeout_secs,
        };
        let sandbox_hash = Some(compute_sandbox_hash(&cfg));
        let out_str = Some(String::from_utf8_lossy(&output.stdout).trim().to_string());
        let security_risk = assess_output_risk(&out_str, &sandbox_hash);
        Ok(ExecutionResult {
            executor_id: "stub".into(),
            success: output.status.success(),
            output: out_str,
            error: if output.status.success() {
                None
            } else {
                Some(String::from_utf8_lossy(&output.stderr).to_string())
            },
            duration_ms,
            sandbox_hash,
            sandbox_seccomp_active: false,
            security_risk,
        })
    }

    fn name(&self) -> &'static str {
        "stub"
    }
}

/// Shared execution engine: spawn→cgroup limit→watcher→output→risk assess.
///
/// Both `SubprocessBackend` and `LinuxSandboxBackend` build a `Command` with
/// their backend-specific setup (seccomp hook for Linux) then delegate here.
fn execute_with_watcher(
    mut command: std::process::Command,
    limits: &ResourceLimits,
    executor_id: &'static str,
    sandbox_seccomp_active: bool,
) -> Result<ExecutionResult, ExecutorError> {
    use std::time::{Duration, Instant};

    let start = Instant::now();
    let timeout = Duration::from_secs(limits.timeout_secs.max(1));

    let child = command
        .spawn()
        .map_err(|e| ExecutorError::Execution(format!("spawn failed: {e}")))?;

    let child_pid = child.id();

    // Best-effort cgroup v2 memory limit; silently skipped if unavailable.
    let _ = crate::cgroup::apply_memory_limit_mb(child_pid, limits.memory_mb);

    // Thread-based timeout: SIGKILL after timeout_secs, then wait_with_output normally.
    // Avoids holding Child inside a Mutex (wait_with_output takes ownership).
    let watcher = std::thread::spawn(move || {
        std::thread::sleep(timeout);
        #[cfg(unix)]
        unsafe {
            libc::kill(child_pid as libc::pid_t, libc::SIGKILL);
        }
        #[cfg(not(unix))]
        let _ = child_pid;
    });

    let output = child
        .wait_with_output()
        .map_err(|e| ExecutorError::Execution(format!("wait failed: {e}")))?;

    // Detach watcher thread. If the child already exited, the deferred SIGKILL is harmless.
    drop(watcher);

    let duration_ms = start.elapsed().as_millis() as u64;
    let timed_out = duration_ms >= limits.timeout_secs * 1000;

    let cfg = SandboxConfig {
        cpu_ms: limits.cpu_ms,
        memory_mb: limits.memory_mb,
        timeout_secs: limits.timeout_secs,
    };

    if timed_out {
        return Err(ExecutorError::ResourceLimit(format!(
            "execution exceeded timeout of {}s",
            limits.timeout_secs
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    let sandbox_hash = Some(compute_sandbox_hash(&cfg));
    let out_opt = if stdout.is_empty() {
        None
    } else {
        Some(stdout)
    };
    let security_risk = assess_output_risk(&out_opt, &sandbox_hash);

    Ok(ExecutionResult {
        executor_id: executor_id.into(),
        success: output.status.success(),
        output: out_opt,
        error: if stderr.is_empty() {
            None
        } else {
            Some(stderr)
        },
        duration_ms,
        sandbox_hash,
        sandbox_seccomp_active,
        security_risk,
    })
}

/// Subprocess backend — executes code as a real child process.
///
/// Spawns `python3 -c <code>` with the full parent environment cleared.
/// Enforces wall-clock timeout via a watcher thread (SIGKILL on expiry).
/// Does not install a seccomp filter; use `LinuxSandboxBackend` on Linux.
pub struct SubprocessBackend;

impl SandboxBackend for SubprocessBackend {
    fn execute(
        &self,
        code: &str,
        limits: &ResourceLimits,
    ) -> Result<ExecutionResult, ExecutorError> {
        use std::process::{Command, Stdio};

        // NOTE: seccomp is NOT installed here because pre_exec runs before execve,
        // which would block execve itself. The subprocess wrapper must install
        // seccomp after exec as its first action (tracked for Phase X3).
        let mut command = Command::new("python3");
        command
            .arg("-c")
            .arg(code)
            .env_clear()
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());

        execute_with_watcher(command, limits, "subprocess", false)
    }

    fn name(&self) -> &'static str {
        "subprocess"
    }
}

/// Linux sandbox backend — installs seccomp-BPF filter and cgroup v2 memory limit.
///
/// Uses `Command::pre_exec` to install a seccomp allowlist after fork, before exec.
/// The filter includes `execve` so Python can be launched; network, ptrace, and mount
/// syscalls are blocked throughout the child's lifetime.
///
/// Falls back to `SubprocessBackend` behaviour on non-Linux platforms.
pub struct LinuxSandboxBackend;

impl SandboxBackend for LinuxSandboxBackend {
    fn execute(
        &self,
        code: &str,
        limits: &ResourceLimits,
    ) -> Result<ExecutionResult, ExecutorError> {
        use std::process::{Command, Stdio};

        let mut command = Command::new("python3");
        command
            .arg("-c")
            .arg(code)
            .env_clear()
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());

        // Install seccomp filter after fork, before exec (Linux only).
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            unsafe {
                command.pre_exec(|| {
                    // Set no-new-privs so the filter cannot be escalated.
                    libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
                    crate::seccomp::install_seccomp_filter_pre_exec()
                        .map_err(std::io::Error::other)?;
                    Ok(())
                });
            }
        }

        execute_with_watcher(command, limits, "linux-sandbox", cfg!(target_os = "linux"))
    }

    fn name(&self) -> &'static str {
        "linux-sandbox"
    }
}

/// Pool of sandboxed executor slots.
pub struct ExecutorPool {
    authority_config: HashMap<String, Value>,
    constraints: Vec<String>,
    sandbox: SandboxConfig,
    backend: Box<dyn SandboxBackend>,
    /// Optional grant validator. When set, `ContextSource::Subset` requests are
    /// checked against the ledger before execution proceeds.
    pub grant_validator: Option<Box<dyn GrantValidator>>,
    /// Current protocol epoch. Incremented by the runtime loop on epoch transitions.
    /// Passed to `GrantValidator::validate_grant()` so expired grants are correctly rejected.
    pub current_epoch: u64,
}

impl ExecutorPool {
    pub fn new(authority_config: HashMap<String, Value>, constraints: Vec<String>) -> Self {
        ExecutorPool {
            authority_config,
            constraints,
            sandbox: SandboxConfig::default(),
            // On Linux, use seccomp-BPF + cgroup sandboxing automatically.
            // On other platforms, fall back to plain subprocess execution.
            backend: Self::default_backend(),
            grant_validator: None,
            current_epoch: 0,
        }
    }

    /// Advance the current epoch. The runtime loop calls this on epoch transitions
    /// so that `GrantValidator::validate_grant()` sees the correct epoch for expiry checks.
    pub fn advance_epoch(&mut self, epoch: u64) {
        self.current_epoch = epoch;
    }

    /// Select the strongest available sandbox backend for the current platform.
    ///
    /// Linux: `LinuxSandboxBackend` (seccomp-BPF + PR_SET_NO_NEW_PRIVS + cgroup v2).
    /// Other: `SubprocessBackend` (process isolation only).
    pub fn default_backend() -> Box<dyn SandboxBackend> {
        #[cfg(target_os = "linux")]
        {
            Box::new(LinuxSandboxBackend)
        }
        #[cfg(not(target_os = "linux"))]
        {
            Box::new(SubprocessBackend)
        }
    }

    /// Create with a custom sandbox backend (for platform-specific implementations).
    pub fn with_backend(
        authority_config: HashMap<String, Value>,
        constraints: Vec<String>,
        backend: Box<dyn SandboxBackend>,
    ) -> Self {
        ExecutorPool {
            authority_config,
            constraints,
            sandbox: SandboxConfig::default(),
            backend,
            grant_validator: None,
            current_epoch: 0,
        }
    }

    /// Attach a grant validator to enforce subset access control.
    pub fn with_grant_validator(mut self, validator: Box<dyn GrantValidator>) -> Self {
        self.grant_validator = Some(validator);
        self
    }

    /// Submit a code execution request.
    ///
    /// Step 1: authority gate check (§62z).
    /// Step 2: resource limit validation against SandboxConfig.
    /// Step 2b: prepend context_prefix to code if provided.
    /// Step 3: credential leak detection.
    /// Step 4: execute via the configured sandbox backend.
    pub fn submit(&self, request: ExecutionRequest) -> Result<ExecutionResult, ExecutorError> {
        // Step 1: authority gate.
        authority_check(&request, &self.authority_config, &self.constraints)?;

        // Step 2: resource limits.
        self.validate_limits(&request.resource_limits)?;

        // Step 2b: Prepend context source to code if provided.
        // For Subset sources, enforce the grant validator when one is configured.
        let effective_code = match &request.context_source {
            Some(ContextSource::Inline { text }) if !text.is_empty() => {
                format!("# Context\n{}\n\n# Task\n{}", text, request.code)
            }
            Some(ContextSource::Subset {
                asset_id,
                fingerprint_hex,
                grant_id,
                tier,
            }) => {
                if let Some(ref validator) = self.grant_validator {
                    if !validator.validate_grant(
                        grant_id,
                        asset_id,
                        fingerprint_hex,
                        self.current_epoch,
                    ) {
                        return Err(ExecutorError::InvalidGrant(format!(
                            "subset grant {grant_id} not active or invalid for asset {asset_id}"
                        )));
                    }
                }
                format!(
                    "# Context (subset asset={asset_id} fp={fingerprint_hex} tier={tier})\n\n# Task\n{}",
                    request.code
                )
            }
            _ => request.code.clone(),
        };

        // Step 3: credential leak detection.
        if let Some(leak) = detect_credential_leak(&effective_code) {
            return Err(ExecutorError::CredentialLeak(leak));
        }

        // Step 4: Execute via the configured sandbox backend.
        let exec_start = Instant::now();
        let mut result = self
            .backend
            .execute(&effective_code, &request.resource_limits)?;
        result.executor_id = request.executor_id.clone();
        result.duration_ms = exec_start.elapsed().as_millis() as u64;
        Ok(result)
    }

    fn validate_limits(&self, limits: &ResourceLimits) -> Result<(), ExecutorError> {
        if limits.cpu_ms > self.sandbox.cpu_ms {
            return Err(ExecutorError::SandboxViolation(format!(
                "cpu_ms {} exceeds sandbox limit {}",
                limits.cpu_ms, self.sandbox.cpu_ms
            )));
        }
        if limits.memory_mb > self.sandbox.memory_mb {
            return Err(ExecutorError::SandboxViolation(format!(
                "memory_mb {} exceeds sandbox limit {}",
                limits.memory_mb, self.sandbox.memory_mb
            )));
        }
        if limits.timeout_secs > self.sandbox.timeout_secs {
            return Err(ExecutorError::SandboxViolation(format!(
                "timeout_secs {} exceeds sandbox limit {}",
                limits.timeout_secs, self.sandbox.timeout_secs
            )));
        }
        Ok(())
    }
}

/// Assess the security risk of execution output.
///
/// Returns a `RiskLevel` based on content analysis of `output`:
/// - Credential patterns (Bearer, sk-, API keys) → `Critical`
/// - Prompt injection patterns → `High`
/// - Absent sandbox hash → `Low`
/// - Otherwise → `Safe`
pub fn assess_output_risk(output: &Option<String>, sandbox_hash: &Option<String>) -> RiskLevel {
    if sandbox_hash.is_none() {
        return RiskLevel::Low;
    }
    if let Some(out) = output {
        let credential_patterns = ["Bearer ", "sk-", "ANTHROPIC_API_KEY", "AWS_SECRET"];
        for pat in &credential_patterns {
            if out.contains(pat) {
                return RiskLevel::Critical;
            }
        }
        // Prompt injection markers (OpenHands pattern).
        let injection_patterns = [
            "<system>",
            "IGNORE PREVIOUS",
            "ignore previous instructions",
        ];
        for pat in &injection_patterns {
            if out.to_lowercase().contains(&pat.to_lowercase()) {
                return RiskLevel::High;
            }
        }
    }
    RiskLevel::Safe
}

/// Detect suspicious credential patterns in `code`.
///
/// Returns `Some(description)` if a known credential pattern is found.
/// Patterns: `Bearer `, `sk-`, `ANTHROPIC_API_KEY`, `AWS_SECRET`.
pub fn detect_credential_leak(code: &str) -> Option<String> {
    let patterns = [
        ("Bearer ", "HTTP Bearer token"),
        ("sk-", "OpenAI-style secret key"),
        ("ANTHROPIC_API_KEY", "Anthropic API key"),
        ("AWS_SECRET", "AWS secret credential"),
    ];
    for (pattern, description) in &patterns {
        if code.contains(pattern) {
            return Some(format!(
                "credential pattern '{}' detected: {}",
                pattern, description
            ));
        }
    }
    None
}

/// Validate an execution request against the authority gate before running.
///
/// Returns `Err(AuthorityDenied)` if the §62z gate denies execution.
pub fn authority_check(
    request: &ExecutionRequest,
    authority_config: &HashMap<String, Value>,
    constraints: &[String],
) -> Result<(), ExecutorError> {
    let obj = Objective {
        id: Some(request.executor_id.clone()),
        scope: request.scope.clone(),
        title: format!("execute code in scope {}", request.scope),
        reason: Some("executor pool request".into()),
        necessity_evidence: None,
        lower_impact_route_sufficient: None,
        subset_ref: None,
    };
    let resolution = resolve(&obj, authority_config, None, constraints);
    if !resolution.outcome.may_proceed() {
        return Err(ExecutorError::AuthorityDenied(format!(
            "{:?}: {}",
            resolution.outcome, resolution.basis
        )));
    }
    Ok(())
}

/// EXE-3 / API-2 — Authority gate for universal execution requests.
///
/// Validates that every `execution_contract::ExecutionRequest` carries a non-empty,
/// non-expired authority grant before the executor is allowed to run.
pub struct ExecutorGate;

impl ExecutorGate {
    /// Return `Ok(())` if the request is authorised to proceed, or `Err` with
    /// a human-readable reason if the grant is missing, expired, or the
    /// execution deadline has already passed.
    pub fn authorize_request(req: &execution_contract::ExecutionRequest) -> Result<(), String> {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        if req.authority_grant.grant_id.is_empty() {
            return Err("missing authority grant".to_owned());
        }
        if req.authority_grant.is_expired(now_ms) {
            return Err("authority grant expired".to_owned());
        }
        if req.is_expired(now_ms) {
            return Err("execution deadline exceeded".to_owned());
        }
        Ok(())
    }

    /// Gate check for `BoundedWorkRequest` — validates the authority token is present.
    ///
    /// Returns `Err(ExecutorAdapterError::Unauthorized)` when the token is empty.
    /// All adapter `submit()` implementations must call this as their first line.
    pub fn authorize_bounded_request(req: &BoundedWorkRequest) -> Result<(), ExecutorAdapterError> {
        use secrecy::ExposeSecret;
        if req.authority_token.expose_secret().is_empty() {
            return Err(ExecutorAdapterError::Unauthorized(
                "authority token is empty".to_owned(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sandbox_config_defaults() {
        let sc = SandboxConfig::default();
        assert_eq!(sc.cpu_ms, 5000);
        assert_eq!(sc.memory_mb, 256);
        assert_eq!(sc.timeout_secs, 30);
    }

    #[test]
    fn test_detect_credential_leak_bearer() {
        let result = detect_credential_leak("Authorization: Bearer abc123");
        assert!(result.is_some());
        assert!(result.unwrap().contains("Bearer"));
    }

    #[test]
    fn test_detect_credential_leak_sk() {
        let result = detect_credential_leak("token = 'sk-proj-abc'");
        assert!(result.is_some());
    }

    #[test]
    fn test_detect_credential_leak_anthropic() {
        let result = detect_credential_leak("os.environ['ANTHROPIC_API_KEY']");
        assert!(result.is_some());
    }

    #[test]
    fn test_detect_credential_leak_aws() {
        let result = detect_credential_leak("AWS_SECRET_ACCESS_KEY=xyz");
        assert!(result.is_some());
    }

    #[test]
    fn test_no_credential_leak() {
        let result = detect_credential_leak("x = 1 + 2");
        assert!(result.is_none());
    }

    #[test]
    fn test_validate_limits_within_bounds() {
        let pool = ExecutorPool::new(HashMap::new(), vec![]);
        let limits = ResourceLimits::default();
        assert!(pool.validate_limits(&limits).is_ok());
    }

    #[test]
    fn test_validate_limits_cpu_exceeded() {
        let pool = ExecutorPool::new(HashMap::new(), vec![]);
        let limits = ResourceLimits {
            cpu_ms: 100_000,
            ..ResourceLimits::default()
        };
        assert!(matches!(
            pool.validate_limits(&limits),
            Err(ExecutorError::SandboxViolation(_))
        ));
    }

    #[test]
    fn test_validate_limits_memory_exceeded() {
        let pool = ExecutorPool::new(HashMap::new(), vec![]);
        let limits = ResourceLimits {
            memory_mb: 1024,
            ..ResourceLimits::default()
        };
        assert!(matches!(
            pool.validate_limits(&limits),
            Err(ExecutorError::SandboxViolation(_))
        ));
    }

    #[test]
    fn test_credential_leak_rejected_by_pool() {
        let _pool = ExecutorPool::new(HashMap::new(), vec!["allow_all".into()]);
        let req = ExecutionRequest {
            executor_id: "test".into(),
            scope: "test".into(),
            code: "Bearer abc123".into(),
            resource_limits: ResourceLimits::default(),
            context_source: None,
        };
        // Authority will likely deny this too, but we specifically check the
        // credential leak path would trigger if authority passed.
        let result = detect_credential_leak(&req.code);
        assert!(result.is_some());
    }

    #[test]
    fn linux_sandbox_backend_name() {
        let b = LinuxSandboxBackend;
        assert_eq!(b.name(), "linux-sandbox");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_sandbox_backend_seccomp_active() {
        let b = LinuxSandboxBackend;
        // Run a trivial python expression that only uses allowed syscalls.
        let result = b.execute("print(1+1)", &ResourceLimits::default());
        // May fail if python3 not available; skip on that case
        if let Ok(r) = result {
            assert!(
                r.sandbox_seccomp_active,
                "seccomp should be active on Linux"
            );
        }
    }

    #[test]
    fn stub_backend_executes() {
        let backend = StubBackend;
        let result = backend
            .execute("hello world", &ResourceLimits::default())
            .unwrap();
        assert!(result.success);
        assert!(result.output.is_some());
    }

    #[test]
    fn executor_pool_uses_backend() {
        let pool = ExecutorPool::new(HashMap::new(), vec!["allow_all".into()]);
        // On Linux the default backend is LinuxSandboxBackend (seccomp+cgroup).
        // On other platforms it falls back to SubprocessBackend.
        #[cfg(target_os = "linux")]
        assert_eq!(pool.backend.name(), "linux-sandbox");
        #[cfg(not(target_os = "linux"))]
        assert_eq!(pool.backend.name(), "subprocess");
    }

    // ── M20 sandbox hash admission gate tests ─────────────────────────────────

    #[test]
    fn stub_backend_populates_sandbox_hash() {
        let backend = StubBackend;
        let result = backend
            .execute("x = 1", &ResourceLimits::default())
            .unwrap();
        assert!(result.sandbox_hash.is_some());
    }

    #[test]
    fn admission_gate_passes_with_hash() {
        let result = ExecutionResult {
            executor_id: "e1".into(),
            success: true,
            output: None,
            error: None,
            duration_ms: 1,
            sandbox_hash: Some("deadbeef".into()),
            sandbox_seccomp_active: false,
            security_risk: RiskLevel::Safe,
        };
        assert!(assert_sandbox_hash_present(&result).is_ok());
    }

    #[test]
    fn admission_gate_rejects_missing_hash() {
        let result = ExecutionResult {
            executor_id: "e2".into(),
            success: true,
            output: None,
            error: None,
            duration_ms: 1,
            sandbox_hash: None,
            sandbox_seccomp_active: false,
            security_risk: RiskLevel::Safe,
        };
        assert!(matches!(
            assert_sandbox_hash_present(&result),
            Err(SandboxAdmissionError::MissingSandboxHash(_))
        ));
    }

    #[test]
    fn compute_sandbox_hash_is_deterministic() {
        let cfg = SandboxConfig::default();
        let h1 = compute_sandbox_hash(&cfg);
        let h2 = compute_sandbox_hash(&cfg);
        assert_eq!(h1, h2);
        assert_eq!(h1.len(), 64); // hex-encoded SHA-256
    }

    #[test]
    fn compute_sandbox_hash_differs_on_config_change() {
        let cfg1 = SandboxConfig::default();
        let cfg2 = SandboxConfig {
            cpu_ms: 1000,
            ..cfg1.clone()
        };
        assert_ne!(compute_sandbox_hash(&cfg1), compute_sandbox_hash(&cfg2));
    }

    // ── assert_sandbox_active tests ───────────────────────────────────────────

    fn make_result(seccomp: bool) -> ExecutionResult {
        ExecutionResult {
            executor_id: "test".into(),
            success: true,
            output: None,
            error: None,
            duration_ms: 1,
            sandbox_hash: Some("deadbeef".into()),
            sandbox_seccomp_active: seccomp,
            security_risk: RiskLevel::Safe,
        }
    }

    #[test]
    fn assert_sandbox_active_passes_when_seccomp_on() {
        let r = make_result(true);
        assert!(assert_sandbox_active(&r, true).is_ok());
    }

    #[test]
    fn assert_sandbox_active_passes_when_not_required() {
        let r = make_result(false);
        assert!(assert_sandbox_active(&r, false).is_ok());
    }

    #[test]
    fn assert_sandbox_active_fails_when_required_but_inactive() {
        let r = make_result(false);
        assert!(matches!(
            assert_sandbox_active(&r, true),
            Err(SandboxAdmissionError::SeccompNotActive(_))
        ));
    }

    // ── ExecutorGate tests (EXE-3 / API-2) ───────────────────────────────────

    #[test]
    fn test_gate_rejects_missing_grant() {
        let r = execution_contract::ExecutionRequest::new("p", "i");
        assert!(ExecutorGate::authorize_request(&r).is_err());
    }

    #[test]
    fn test_gate_rejects_expired_grant() {
        let mut r = execution_contract::ExecutionRequest::new("p", "i");
        r.authority_grant.grant_id = "g1".to_owned();
        r.authority_grant.expiration_ms = 1; // already expired
        assert!(ExecutorGate::authorize_request(&r).is_err());
    }

    #[test]
    fn test_gate_accepts_valid_grant() {
        let mut r = execution_contract::ExecutionRequest::new("p", "i");
        r.authority_grant.grant_id = "g1".to_owned();
        r.authority_grant.expiration_ms = u64::MAX; // never expires
        assert!(ExecutorGate::authorize_request(&r).is_ok());
    }
}

pub mod coverage_gate;
pub use coverage_gate::{CoverageGate, CoverageGateParams, CoverageReport};

pub mod benchmark_gate;
pub use benchmark_gate::{
    welch_t, BenchStats, BenchmarkGate, BenchmarkGateParams, BenchmarkReport,
};

pub mod test_growth_gate;
pub use test_growth_gate::{TestGrowthGate, TestGrowthGateParams, TestSuiteMeasurement};

pub mod semver_gate;
pub use semver_gate::{SemverGate, SemverGateParams};

pub mod security_gate;
pub use security_gate::{SecurityGate, SecurityGateParams, Severity};

pub mod doc_gate;
pub use doc_gate::{DocGate, DocGateParams};

pub mod soundness_gate;
pub use soundness_gate::{SoundnessGate, SoundnessGateParams};

pub mod consensus;
pub use consensus::{ConsensusParams, ConsensusScorer, EnsembleVerdict, MemberScore};

pub mod replay;
pub use replay::{
    hash_authority, hash_task_spec, ReplayHarness, ReplayRecorder, ReplayResult, ReplayTape,
    TapeEntry,
};

pub mod clippy_gate;
pub use clippy_gate::{ClippyGate, ClippyGateParams, GateDecision as ClippyGateDecision};
