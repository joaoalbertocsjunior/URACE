//! Wave 5 — Universal Execution Contract for URACE.
//!
//! Every executor (Wasmtime, subprocess, remote AI agent) operates against this
//! typed request/response pair. The contract carries the authority grant,
//! allowed operations, resource budget, deadlines, isolation, idempotency, and
//! evidence requirements — so any executor can be swapped in without changing
//! the dispatch layer.
//!
//! The types in this module are intentionally distinct from the legacy
//! `ExecutionRequest` / `ExecutionResult` in `lib.rs`, which model the
//! sandbox-pool code-execution path. New executor adapters should target this
//! contract.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use uuid::Uuid;

// ── Cancellation infrastructure ───────────────────────────────────────────────

/// Atomic cancellation signal shared between the dispatch layer and a running poll loop.
///
/// Created per-handle at submit time. `cancel()` stores `true`; poll loops check
/// `is_cancelled()` between iterations and break early when it returns `true`.
#[derive(Clone, Debug)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl CancellationToken {
    /// Create a new, unset token.
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Signal cancellation. After this call `is_cancelled()` returns `true`.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Returns `true` if `cancel()` has been called.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// Universal execution request — passed from dispatch to any executor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionRequest {
    /// Immutable work identifier (UUID v7).
    pub work_id: String,
    /// Product identity reference.
    pub product_id: String,
    /// Authoritative intent reference (digest of accepted intent).
    pub intent_ref: String,
    /// Authority grant — serialized authority capability.
    pub authority_grant: AuthorityGrant,
    /// Allowed operations for this execution.
    pub allowed_operations: Vec<AllowedOperation>,
    /// Resource budget.
    pub resource_budget: ResourceBudget,
    /// Execution deadline (Unix timestamp millis).
    pub deadline_ms: u64,
    /// Isolation requirements.
    pub isolation: IsolationLevel,
    /// Cancellation token (UUID).
    pub cancellation_token: String,
    /// Idempotency key (UUID v7).
    pub idempotency_key: String,
    /// Required output format.
    pub output_format: OutputFormat,
    /// Evidence requirements.
    pub evidence_requirements: EvidenceRequirements,
    /// Acceptance criteria description.
    pub acceptance_criteria: String,
}

impl ExecutionRequest {
    /// Construct a new request with fresh UUID v7 identifiers and permissive defaults.
    /// Callers must populate `authority_grant`, `allowed_operations`, and the budget.
    pub fn new(product_id: &str, intent_ref: &str) -> Self {
        Self {
            work_id: Uuid::now_v7().to_string(),
            product_id: product_id.to_owned(),
            intent_ref: intent_ref.to_owned(),
            authority_grant: AuthorityGrant::default(),
            allowed_operations: vec![],
            resource_budget: ResourceBudget::default(),
            deadline_ms: u64::MAX,
            isolation: IsolationLevel::Subprocess,
            cancellation_token: Uuid::now_v7().to_string(),
            idempotency_key: Uuid::now_v7().to_string(),
            output_format: OutputFormat::Json,
            evidence_requirements: EvidenceRequirements::default(),
            acceptance_criteria: String::new(),
        }
    }

    /// True if `now_ms` exceeds the deadline.
    pub fn is_expired(&self, now_ms: u64) -> bool {
        now_ms > self.deadline_ms
    }
}

/// Authority capability granted to an executor for a single work item.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AuthorityGrant {
    /// Unique grant identifier.
    pub grant_id: String,
    /// Authority that issued the grant.
    pub issuer: String,
    /// Executor identity (subject).
    pub subject: String,
    /// Scopes granted (strings — interpreted by the authority gate).
    pub scope: Vec<String>,
    /// Expiration (Unix ms). Zero means no expiry.
    pub expiration_ms: u64,
    /// Issuer signature over the grant (Ed25519).
    pub signature: Vec<u8>,
}

impl AuthorityGrant {
    /// True if the grant has a non-zero expiration and `now_ms` is past it.
    pub fn is_expired(&self, now_ms: u64) -> bool {
        self.expiration_ms > 0 && now_ms > self.expiration_ms
    }
}

/// Operations the executor may perform during this work item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AllowedOperation {
    /// Read product source tree.
    ReadSource,
    /// Write product source tree.
    WriteSource,
    /// Run the test suite.
    RunTests,
    /// Read build/produced artifacts.
    ReadArtifacts,
    /// Write build/produced artifacts.
    WriteArtifacts,
    /// Access the network. Empty allowed_domains means no restriction;
    /// non-empty is an allowlist.
    NetworkAccess { allowed_domains: Vec<String> },
    /// Spawn subprocesses.
    SubprocessSpawn,
}

/// Resource budget granted to the executor. `None` = unlimited.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ResourceBudget {
    /// Max CPU time in milliseconds.
    pub max_cpu_ms: Option<u64>,
    /// Max memory in bytes.
    pub max_memory_bytes: Option<u64>,
    /// Max persistent storage in bytes.
    pub max_storage_bytes: Option<u64>,
    /// Max network IO in bytes.
    pub max_network_bytes: Option<u64>,
    /// Max monetary cost in USD millicents (10^-5 USD).
    pub max_cost_usd_millicents: Option<u64>,
}

/// Isolation boundary requested by dispatch.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub enum IsolationLevel {
    /// OS process with env_clear + seccomp (default).
    #[default]
    Subprocess,
    /// Wasmtime WASI sandbox.
    Wasmtime,
    /// OCI container.
    Container,
    /// Microvm.
    VM,
}

/// Required output format for the executor result.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub enum OutputFormat {
    /// Structured JSON.
    #[default]
    Json,
    /// Plain text.
    Text,
    /// Binary blob.
    Binary,
}

/// Evidence attachments the response must carry.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct EvidenceRequirements {
    /// Must include test run results.
    pub require_test_results: bool,
    /// Must include a DSSE envelope.
    pub require_dsse_envelope: bool,
    /// Must include SLSA provenance.
    pub require_provenance: bool,
}

// ---- Response ----------------------------------------------------------------

/// Universal execution response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResponse {
    /// Links back to `ExecutionRequest::work_id`.
    pub work_id: String,
    /// UUID v7 for this response.
    pub execution_id: String,
    /// Completion status.
    pub status: ExecutionStatus,
    /// Changed artifacts (path → content digest).
    pub changed_artifacts: HashMap<String, String>,
    /// Structured result payload.
    pub result: serde_json::Value,
    /// Resource consumption.
    pub resource_consumed: ResourceConsumed,
    /// Structured logs (last N lines).
    pub logs: Vec<String>,
    /// Evidence references (DSSE envelope IDs or hashes).
    pub evidence_refs: Vec<String>,
    /// Provenance chain references.
    pub provenance: Vec<String>,
    /// Failure classification if status is `Failed`.
    pub failure_class: Option<FailureClass>,
    /// Responder's Ed25519 public key (hex).
    pub responder_pubkey: String,
    /// Ed25519 signature over work_id || execution_id || status.
    pub signature: Vec<u8>,
}

impl ExecutionResponse {
    /// Construct a success response skeleton. Callers must populate signature + pubkey.
    pub fn success(work_id: &str) -> Self {
        Self {
            work_id: work_id.to_owned(),
            execution_id: Uuid::now_v7().to_string(),
            status: ExecutionStatus::Completed,
            changed_artifacts: HashMap::new(),
            result: serde_json::Value::Null,
            resource_consumed: ResourceConsumed::default(),
            logs: vec![],
            evidence_refs: vec![],
            provenance: vec![],
            failure_class: None,
            responder_pubkey: String::new(),
            signature: vec![],
        }
    }

    /// AUTH-009 — executor must NOT independently accept its own work.
    /// Always returns false; acceptance is URACE's responsibility.
    pub fn is_self_accepted(&self) -> bool {
        false
    }
}

/// Terminal status of an execution.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ExecutionStatus {
    /// Completed successfully.
    Completed,
    /// Failed with a classifiable reason.
    Failed,
    /// Exceeded its deadline.
    TimedOut,
    /// Was cancelled via the cancellation token.
    Cancelled,
    /// Rejected by the authority gate.
    AuthorizationDenied,
}

/// Measured resource consumption.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ResourceConsumed {
    /// CPU time in milliseconds.
    pub cpu_ms: u64,
    /// Peak memory in bytes.
    pub memory_peak_bytes: u64,
    /// Storage bytes written.
    pub storage_bytes: u64,
    /// Network bytes transferred.
    pub network_bytes: u64,
    /// Monetary cost in USD millicents.
    pub cost_usd_millicents: u64,
}

/// Classified failure reason.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FailureClass {
    /// Rejected by the authority gate.
    AuthorizationDenied,
    /// Hit a resource ceiling.
    ResourceExhausted,
    /// Executor-internal error with a message.
    ExecutorError(String),
    /// Exceeded deadline.
    TimedOut,
    /// Input was malformed.
    InvalidInput(String),
    /// Sandbox boundary was breached.
    SandboxEscape,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_token_starts_unset() {
        let token = CancellationToken::new();
        assert!(!token.is_cancelled());
        token.cancel();
        assert!(token.is_cancelled());
    }

    #[test]
    fn cancellation_token_clone_shares_state() {
        let token = CancellationToken::new();
        let clone = token.clone();
        token.cancel();
        assert!(
            clone.is_cancelled(),
            "clone must observe the same AtomicBool"
        );
    }

    #[test]
    fn test_execution_request_work_id_is_uuid_v7() {
        let req = ExecutionRequest::new("product-1", "intent-abc");
        assert_eq!(req.work_id.len(), 36);
        assert_eq!(&req.work_id[14..15], "7"); // UUID v7 version digit
    }

    #[test]
    fn test_execution_request_not_expired_by_default() {
        let req = ExecutionRequest::new("p", "i");
        assert!(!req.is_expired(u64::MAX - 1));
    }

    #[test]
    fn test_authority_grant_expiration() {
        let mut grant = AuthorityGrant::default();
        grant.expiration_ms = 1000;
        assert!(grant.is_expired(1001));
        assert!(!grant.is_expired(999));
        // Zero expiration means no expiry.
        grant.expiration_ms = 0;
        assert!(!grant.is_expired(u64::MAX));
    }

    #[test]
    fn test_executor_cannot_self_accept() {
        // AUTH-009: executor must not independently accept its own work.
        let resp = ExecutionResponse::success("work-1");
        assert!(!resp.is_self_accepted());
    }

    #[test]
    fn test_execution_response_has_signature_field() {
        let resp = ExecutionResponse::success("work-1");
        // Signature field exists (initially empty — must be populated by executor before sending).
        let _ = resp.signature;
    }

    #[test]
    fn test_resource_budget_default_all_none() {
        let budget = ResourceBudget::default();
        assert!(budget.max_cpu_ms.is_none());
        assert!(budget.max_memory_bytes.is_none());
        assert!(budget.max_storage_bytes.is_none());
        assert!(budget.max_network_bytes.is_none());
        assert!(budget.max_cost_usd_millicents.is_none());
    }

    #[test]
    fn test_isolation_level_default_subprocess() {
        assert_eq!(IsolationLevel::default(), IsolationLevel::Subprocess);
    }

    #[test]
    fn test_output_format_default_json() {
        assert_eq!(OutputFormat::default(), OutputFormat::Json);
    }

    #[test]
    fn test_execution_response_default_status_is_completed() {
        let resp = ExecutionResponse::success("w1");
        assert_eq!(resp.status, ExecutionStatus::Completed);
        assert!(resp.failure_class.is_none());
    }

    #[test]
    fn test_execution_request_roundtrip_json() {
        let req = ExecutionRequest::new("p", "i");
        let json = serde_json::to_string(&req).unwrap();
        let back: ExecutionRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(back.work_id, req.work_id);
        assert_eq!(back.product_id, "p");
    }
}
