use globset::GlobSet;
use rust_decimal::Decimal;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Idempotency key — uuid v7, time-ordered.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RequestId(pub String);

impl RequestId {
    pub fn new() -> Self {
        Self(uuid::Uuid::now_v7().to_string())
    }
}

impl Default for RequestId {
    fn default() -> Self {
        Self::new()
    }
}

/// A work request with hard bounds — submitted to any ExecutorAdapter implementation.
///
/// `authority_token` is wrapped in `SecretString` so it cannot be accidentally
/// logged or printed via Debug/Display.
///
/// `allowed_paths` and `forbidden_paths` are compiled GlobSets — callers build
/// them via `GlobSetBuilder`. An empty `allowed_paths` means "no path restriction".
pub struct BoundedWorkRequest {
    pub request_id: RequestId,
    pub intent_ref: String,
    pub authority_token: SecretString,
    pub allowed_paths: GlobSet, // empty GlobSet = no restriction
    pub forbidden_paths: GlobSet,
    pub max_cost_usd: Decimal, // exact decimal budget ceiling
    pub timeout_seconds: u64,
    pub baseline_state_id: String,
    pub work_payload: String, // opaque task description / prompt
    /// Rule D: when `true`, the adapter captures trace evidence but MUST
    /// NOT perform any external side effect (no file writes, no network
    /// calls that mutate state, no key material access).
    pub audit_mode: bool,
}

impl std::fmt::Debug for BoundedWorkRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoundedWorkRequest")
            .field("request_id", &self.request_id)
            .field("intent_ref", &self.intent_ref)
            .field("authority_token", &"[REDACTED]")
            .field("max_cost_usd", &self.max_cost_usd)
            .field("timeout_seconds", &self.timeout_seconds)
            .field("baseline_state_id", &self.baseline_state_id)
            .field("audit_mode", &self.audit_mode)
            .finish()
    }
}

/// Builder for `BoundedWorkRequest`.
///
/// Compiles `allowed_patterns` and `forbidden_patterns` via `GlobSetBuilder`
/// so callers supply plain glob strings rather than pre-compiled sets.
pub struct BoundedWorkRequestBuilder {
    intent_ref: String,
    authority_token: SecretString,
    max_cost_usd: Decimal,
    timeout_seconds: u64,
    baseline_state_id: String,
    work_payload: String,
    allowed_patterns: Vec<String>,
    forbidden_patterns: Vec<String>,
    audit_mode: bool,
}

impl BoundedWorkRequestBuilder {
    pub fn new(
        intent_ref: impl Into<String>,
        authority_token: SecretString,
        max_cost_usd: Decimal,
        timeout_seconds: u64,
        baseline_state_id: impl Into<String>,
        work_payload: impl Into<String>,
    ) -> Self {
        Self {
            intent_ref: intent_ref.into(),
            authority_token,
            max_cost_usd,
            timeout_seconds,
            baseline_state_id: baseline_state_id.into(),
            work_payload: work_payload.into(),
            allowed_patterns: Vec::new(),
            forbidden_patterns: Vec::new(),
            audit_mode: false,
        }
    }

    pub fn allowed_patterns(mut self, patterns: Vec<String>) -> Self {
        self.allowed_patterns = patterns;
        self
    }

    pub fn forbidden_patterns(mut self, patterns: Vec<String>) -> Self {
        self.forbidden_patterns = patterns;
        self
    }

    /// Rule D: enable audit mode. When `true`, adapters capture trace
    /// evidence but MUST NOT perform any external side effect.
    pub fn audit_mode(mut self, flag: bool) -> Self {
        self.audit_mode = flag;
        self
    }

    pub fn build(self) -> Result<BoundedWorkRequest, ExecutorAdapterError> {
        let allowed_paths = compile_globset(&self.allowed_patterns)?;
        let forbidden_paths = compile_globset(&self.forbidden_patterns)?;
        Ok(BoundedWorkRequest {
            request_id: RequestId::new(),
            intent_ref: self.intent_ref,
            authority_token: self.authority_token,
            allowed_paths,
            forbidden_paths,
            max_cost_usd: self.max_cost_usd,
            timeout_seconds: self.timeout_seconds,
            baseline_state_id: self.baseline_state_id,
            work_payload: self.work_payload,
            audit_mode: self.audit_mode,
        })
    }
}

fn compile_globset(patterns: &[String]) -> Result<GlobSet, ExecutorAdapterError> {
    let mut builder = globset::GlobSetBuilder::new();
    for pattern in patterns {
        let glob = globset::Glob::new(pattern).map_err(|e| {
            ExecutorAdapterError::Internal(format!("invalid glob pattern {pattern:?}: {e}"))
        })?;
        builder.add(glob);
    }
    builder
        .build()
        .map_err(|e| ExecutorAdapterError::Internal(format!("failed to compile GlobSet: {e}")))
}

/// Opaque handle returned by ExecutorAdapter::submit().
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExecutionHandle {
    pub handle_id: String, // uuid v7
    pub request_id: RequestId,
}

impl ExecutionHandle {
    pub fn new(request_id: RequestId) -> Self {
        Self {
            handle_id: uuid::Uuid::now_v7().to_string(),
            request_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecutionStatus {
    Pending,
    Running,
    Completed,
    Failed { reason: String },
    Cancelled,
    TimedOut,
}

/// Result returned by ExecutorAdapter::collect().
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResult {
    pub handle_id: String,
    pub request_id: RequestId,
    pub status: ExecutionStatus,
    pub output: Option<String>,
    pub artifact_hashes: Vec<String>, // SHA-256 hex of each produced artifact
    pub raw_logs: Vec<String>,
    pub tokens_used: u64,
    pub actual_cost_usd: Decimal,
    pub wall_seconds: u64,
    pub provenance_metadata: serde_json::Value, // executor-specific attestation blob
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CancellationReceipt {
    pub handle_id: String,
    pub request_id: RequestId,
    pub cancelled_at_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Capability {
    CodeEditing,
    ShellExecution,
    FileSystem,
    WebBrowsing,
    ModelInference,
    Sandboxed,
    NetworkAccess,
}

#[derive(Debug, Error)]
pub enum ExecutorAdapterError {
    #[error("executor not available: {0}")]
    Unavailable(String),
    #[error("work request rejected — authority token invalid")]
    AuthorityTokenInvalid,
    #[error("work request rejected — path outside allowed scope: {0}")]
    PathViolation(String),
    #[error("work request rejected — budget {budget} below minimum")]
    InsufficientBudget { budget: String },
    #[error("handle {0} not found")]
    HandleNotFound(String),
    #[error("collect called on non-terminal handle {0}")]
    NotTerminal(String),
    #[error("executor internal error: {0}")]
    Internal(String),
    #[error("executor unauthorized: {0}")]
    Unauthorized(String),
}

/// Universal executor contract. All executor implementations must implement this trait.
///
/// # Invariants
/// - `submit()` MUST validate that `request.forbidden_paths` does not overlap with
///   `request.allowed_paths` before dispatching.
/// - `collect()` MUST only return Ok when `status()` is Completed, Failed, or TimedOut.
/// - `cancel()` is idempotent — cancelling an already-terminal handle returns a receipt.
pub trait ExecutorAdapter: Send + Sync {
    fn capabilities(&self) -> Vec<Capability>;

    fn submit(&self, request: BoundedWorkRequest) -> Result<ExecutionHandle, ExecutorAdapterError>;

    fn status(&self, handle: &ExecutionHandle) -> Result<ExecutionStatus, ExecutorAdapterError>;

    fn collect(&self, handle: &ExecutionHandle) -> Result<ExecutionResult, ExecutorAdapterError>;

    fn cancel(&self, handle: &ExecutionHandle)
        -> Result<CancellationReceipt, ExecutorAdapterError>;
}

/// Compare two authority tokens in constant time to prevent timing attacks.
///
/// Uses `subtle::ConstantTimeEq` on the UTF-8 byte representation.
/// Returns true only when both tokens are byte-identical.
pub fn authority_tokens_equal(a: &SecretString, b: &SecretString) -> bool {
    use secrecy::ExposeSecret;
    use subtle::ConstantTimeEq;
    let a_bytes = a.expose_secret().as_bytes();
    let b_bytes = b.expose_secret().as_bytes();
    if a_bytes.len() != b_bytes.len() {
        return false;
    }
    a_bytes.ct_eq(b_bytes).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use secrecy::SecretString;

    #[test]
    fn request_id_is_unique() {
        let a = RequestId::new();
        let b = RequestId::new();
        assert_ne!(a, b);
    }

    #[test]
    fn execution_handle_new_has_different_handle_ids() {
        let rid = RequestId::new();
        let h1 = ExecutionHandle::new(rid.clone());
        let h2 = ExecutionHandle::new(rid);
        assert_ne!(h1.handle_id, h2.handle_id);
    }

    #[test]
    fn bounded_work_request_debug_redacts_token() {
        let secret_value = "super-secret-token-xyz";
        let req = BoundedWorkRequestBuilder::new(
            "intent-1",
            SecretString::new(secret_value.to_string()),
            Decimal::new(100, 2),
            30,
            "base-state-1",
            "do some work",
        )
        .build()
        .expect("builder should succeed");

        let debug_output = format!("{req:?}");
        assert!(
            !debug_output.contains(secret_value),
            "Debug output must not contain the token value; got: {debug_output}"
        );
        assert!(
            debug_output.contains("[REDACTED]"),
            "Debug output must contain [REDACTED]; got: {debug_output}"
        );
    }

    #[test]
    fn authority_tokens_equal_same_value() {
        let a = SecretString::new("token-abc".to_string());
        let b = SecretString::new("token-abc".to_string());
        assert!(authority_tokens_equal(&a, &b));
    }

    #[test]
    fn authority_tokens_equal_different_value() {
        let a = SecretString::new("token-abc".to_string());
        let b = SecretString::new("token-xyz".to_string());
        assert!(!authority_tokens_equal(&a, &b));
    }

    #[test]
    fn authority_tokens_equal_different_length() {
        let a = SecretString::new("short".to_string());
        let b = SecretString::new("much-longer-token".to_string());
        assert!(!authority_tokens_equal(&a, &b));
    }

    #[test]
    fn audit_mode_defaults_false_and_round_trips() {
        let req_default = BoundedWorkRequestBuilder::new(
            "intent-audit-default",
            SecretString::new("t".to_string()),
            Decimal::new(10, 2),
            10,
            "b",
            "w",
        )
        .build()
        .expect("builder should succeed");
        assert!(
            !req_default.audit_mode,
            "audit_mode must default to false (Rule D)"
        );

        let req_on = BoundedWorkRequestBuilder::new(
            "intent-audit-on",
            SecretString::new("t".to_string()),
            Decimal::new(10, 2),
            10,
            "b",
            "w",
        )
        .audit_mode(true)
        .build()
        .expect("builder should succeed");
        assert!(req_on.audit_mode, "audit_mode(true) must flip the field");
    }

    #[test]
    fn builder_compiles_glob_patterns() {
        let result = BoundedWorkRequestBuilder::new(
            "intent-glob-test",
            SecretString::new("tok".to_string()),
            Decimal::new(50, 2),
            60,
            "base-state-2",
            "task payload",
        )
        .allowed_patterns(vec!["src/**/*.rs".to_string()])
        .build();

        assert!(
            result.is_ok(),
            "builder with valid glob should succeed; got: {result:?}"
        );
    }
}
