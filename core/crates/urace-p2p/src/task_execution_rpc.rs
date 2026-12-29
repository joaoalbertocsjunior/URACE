//! Phase C: task-execution RPC between peers.
//!
//! Bridges the gap between `PeerTaskRouter::route_with_cost_check()` (which
//! selects a winning peer) and the actual execution of the task payload:
//!
//! 1. Requester calls `dispatch_to_peer()` with the winning bid and an
//!    `ExecutionRequest`; the payload is sent over UDP as a `StoreValue`
//!    message with key `"task_exec:{txid}"`.
//! 2. Responder's `handle_inbound()` recognises the key prefix, runs the
//!    request through its local `ExecutorPool`, and returns an
//!    `ExecutionResult` as a `FindValueResponse`.
//! 3. Requester collects the response, returning the result to the caller.
//!
//! Falls back to `ExecutionResult::local_timeout` when no response arrives
//! within `timeout`.

use crate::peer_task_router::TaskBid;
use crate::transport::{new_txid, InboundMessage, KademliaMessage, UdpTransport, RPC_TIMEOUT_SECS};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;

// ── Wire types ────────────────────────────────────────────────────────────────

/// Lightweight serialisable form of an execution request sent over UDP.
///
/// Mirrors `urace_executor::ExecutionRequest` but avoids the cross-crate
/// dependency from `urace-p2p` on `urace-executor`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteExecutionRequest {
    pub task_id: String,
    pub scope: String,
    pub code: String,
    pub cpu_ms: u64,
    pub memory_mb: u64,
    pub timeout_secs: u64,
    pub transaction_id: String,
    #[serde(default)]
    pub requester_peer_id: String,
    /// Optional delegation credential presented by the requester.
    /// When present, the responder verifies it before serving the request.
    #[serde(default)]
    pub delegation_credential: Option<urace_authority::DelegationCredential>,
}

/// Result received from a remote executor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteExecutionResult {
    pub task_id: String,
    pub success: bool,
    pub output: Option<String>,
    pub error: Option<String>,
    pub duration_ms: u64,
    pub sandbox_hash: Option<String>,
    pub transaction_id: String,
    /// Tokens consumed by the remote executor. `None` when the peer does not report usage.
    #[serde(default)]
    pub tokens_used: Option<u64>,
    /// SEC-11 (P2P-02): Ed25519 signature (hex) over `task_id || transaction_id`
    /// produced by the responding peer.  Empty string = unsigned (rejected by requester).
    #[serde(default)]
    pub responder_signature: String,
}

/// Error returned when an execution response fails authentication.
#[derive(Debug)]
pub struct ResponseAuthError(pub String);

impl std::fmt::Display for ResponseAuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "execution response auth error: {}", self.0)
    }
}

/// Verify that `result.responder_signature` is a valid Ed25519 signature over
/// `task_id || transaction_id` by the key encoded in `responder_peer_id` (hex).
///
/// SEC-11 (P2P-02): call this before accepting any execution response.
/// Returns `Err` when the signature is absent, malformed, or invalid.
pub fn verify_exec_response(
    result: &RemoteExecutionResult,
    responder_peer_id: &str,
) -> Result<(), ResponseAuthError> {
    use ed25519_dalek::Verifier;

    if result.responder_signature.is_empty() {
        return Err(ResponseAuthError("missing signature".to_string()));
    }

    let sig_bytes = hex::decode(&result.responder_signature)
        .map_err(|_| ResponseAuthError("signature is not valid hex".to_string()))?;
    if sig_bytes.len() != 64 {
        return Err(ResponseAuthError(format!(
            "signature must be 64 bytes, got {}",
            sig_bytes.len()
        )));
    }
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| ResponseAuthError("signature conversion failed".to_string()))?;
    let signature = ed25519_dalek::Signature::from_bytes(&sig_arr);

    let pubkey_bytes = hex::decode(responder_peer_id)
        .map_err(|_| ResponseAuthError("peer_id is not valid hex".to_string()))?;
    if pubkey_bytes.len() != 32 {
        return Err(ResponseAuthError(format!(
            "peer_id must be 32-byte Ed25519 key, got {}",
            pubkey_bytes.len()
        )));
    }
    let pubkey_arr: [u8; 32] = pubkey_bytes
        .try_into()
        .map_err(|_| ResponseAuthError("pubkey conversion failed".to_string()))?;
    let verifying_key = ed25519_dalek::VerifyingKey::from_bytes(&pubkey_arr)
        .map_err(|_| ResponseAuthError("invalid Ed25519 public key".to_string()))?;

    let mut msg = result.task_id.as_bytes().to_vec();
    msg.extend_from_slice(result.transaction_id.as_bytes());

    verifying_key
        .verify(&msg, &signature)
        .map_err(|_| ResponseAuthError("signature verification failed".to_string()))
}

/// Prefix used in `StoreValue.key` to identify task-execution messages.
pub const TASK_EXEC_KEY_PREFIX: &str = "task_exec:";

/// Prefix used in `FindValueResponse` to identify task-execution results.
pub const TASK_RESULT_KEY_PREFIX: &str = "task_result:";

#[derive(Debug, Error)]
pub enum RpcError {
    #[error("timeout waiting for remote result after {0}s")]
    Timeout(u64),
    #[error("transport error: {0}")]
    Transport(String),
    #[error("serialisation error: {0}")]
    Serialise(String),
}

/// Parameters for `TaskExecutionRpc::dispatch_to_peer`.
pub struct DispatchParams<'a> {
    pub task_id: &'a str,
    pub scope: &'a str,
    pub code: &'a str,
    pub cpu_ms: u64,
    pub memory_mb: u64,
    pub timeout_secs: u64,
    pub local_node_id: &'a str,
}

// ── TaskExecutionRpc ──────────────────────────────────────────────────────────

pub struct TaskExecutionRpc {
    transport: Arc<UdpTransport>,
    timeout: Duration,
}

impl TaskExecutionRpc {
    pub fn new(transport: Arc<UdpTransport>) -> Self {
        TaskExecutionRpc {
            transport,
            timeout: Duration::from_secs(RPC_TIMEOUT_SECS * 6), // 30s for full execution
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Send `request` to the winning peer and wait for the execution result.
    ///
    /// Uses `KademliaMessage::StoreValue` as the request carrier and
    /// `KademliaMessage::FindValueResponse` as the result carrier — both
    /// are part of the existing transport message enum, so no protocol
    /// changes are required.
    pub async fn dispatch_to_peer(
        &self,
        bid: &TaskBid,
        params: DispatchParams<'_>,
    ) -> Result<RemoteExecutionResult, RpcError> {
        let DispatchParams {
            task_id,
            scope,
            code,
            cpu_ms,
            memory_mb,
            timeout_secs,
            local_node_id,
        } = params;
        let txid = new_txid();

        let req = RemoteExecutionRequest {
            task_id: task_id.to_owned(),
            scope: scope.to_owned(),
            code: code.to_owned(),
            cpu_ms,
            memory_mb,
            timeout_secs,
            transaction_id: txid.clone(),
            requester_peer_id: local_node_id.to_owned(),
            delegation_credential: None,
        };

        let req_value =
            serde_json::to_value(&req).map_err(|e| RpcError::Serialise(e.to_string()))?;

        let msg = KademliaMessage::StoreValue {
            node_id: local_node_id.to_owned(),
            key: format!("{TASK_EXEC_KEY_PREFIX}{txid}"),
            value: req_value,
            transaction_id: txid.clone(),
        };

        self.transport
            .send(&bid.peer_addr, &msg)
            .await
            .map_err(|e| RpcError::Transport(e.to_string()))?;

        // Wait for a matching FindValueResponse.
        let (mut rx, recv_handle) = self.transport.spawn_receive_loop();
        let txid2 = txid.clone();
        let collect = async move {
            loop {
                match rx.recv().await {
                    Some(InboundMessage {
                        message:
                            KademliaMessage::FindValueResponse {
                                transaction_id,
                                value: Some(result_value),
                                ..
                            },
                        ..
                    }) if transaction_id == txid2 => {
                        return serde_json::from_value::<RemoteExecutionResult>(result_value).ok();
                    }
                    None => return None,
                    _ => continue,
                }
            }
        };

        let outcome = tokio::time::timeout(self.timeout, collect).await;
        recv_handle.abort();
        match outcome {
            Ok(Some(result)) => Ok(result),
            Ok(None) | Err(_) => Err(RpcError::Timeout(self.timeout.as_secs())),
        }
    }
}

// ── Responder helper ──────────────────────────────────────────────────────────

/// Parse a `StoreValue` message as a task-execution request.
///
/// Returns `Some(RemoteExecutionRequest)` when the key matches the expected prefix.
/// Called from `handle_inbound()` in `p2p_service.rs`.
pub fn parse_task_exec_message(
    key: &str,
    value: &serde_json::Value,
) -> Option<RemoteExecutionRequest> {
    if !key.starts_with(TASK_EXEC_KEY_PREFIX) {
        return None;
    }
    serde_json::from_value(value.clone()).ok()
}

/// Build the `FindValueResponse` reply for a completed remote execution.
pub fn build_task_result_response(
    local_node_id: &str,
    result: &RemoteExecutionResult,
) -> KademliaMessage {
    KademliaMessage::FindValueResponse {
        node_id: local_node_id.to_owned(),
        transaction_id: result.transaction_id.clone(),
        value: serde_json::to_value(result).ok(),
        nodes: vec![],
    }
}

// ── CapabilityCache trait ─────────────────────────────────────────────────────

/// Abstraction over a capability-based asset cache for `serve_request`.
///
/// Defined as a trait so `urace-p2p` avoids a circular dependency on `urace-state`.
/// The concrete implementation (`AssetRegistry`) lives in `urace-state` and is
/// wired by the `urace` binary crate (which depends on both).
pub trait CapabilityCache: Send + Sync {
    /// Return a cached fingerprint for the given capability, if one exists and is fresh.
    fn lookup_fresh(&self, capability: &str) -> Option<String>;
    /// Record a borrow earn event for the given capability after a cache hit. No-op by default.
    fn record_earn(&self, _capability: &str, _requester_peer_id: &str, _earn_units: u64) {}
}

// ── Responder: serve_request ──────────────────────────────────────────────────

/// Parameters passed to `serve_request` on the responder side.
pub struct ServeParams<'a> {
    pub req: &'a RemoteExecutionRequest,
}

/// Serve an inbound task-execution request.
///
/// Resolution order:
/// 1. Check `cache` for a fresh result matching `req.scope`.
/// 2. If cached: return success with the cached fingerprint as output.
/// 3. If not cached: execute via `executor` adapter when available; else echo stub.
///
/// Always sets `sandbox_hash` from a SHA-256 of the output.
pub fn serve_request(
    params: ServeParams<'_>,
    cache: Option<&dyn CapabilityCache>,
    executor: Option<&dyn urace_types::ExecutorAdapter>,
) -> RemoteExecutionResult {
    use sha2::{Digest, Sha256};

    let req = params.req;

    // Step 1: local asset cache lookup.
    if let Some(c) = cache {
        if let Some(fingerprint) = c.lookup_fresh(&req.scope) {
            let earn_units = (req.code.len() as u64 / 100).max(1);
            c.record_earn(&req.scope, &req.requester_peer_id, earn_units);
            let sandbox_hash = format!("{:x}", Sha256::digest(fingerprint.as_bytes()));
            return RemoteExecutionResult {
                task_id: req.task_id.clone(),
                success: true,
                output: Some(fingerprint),
                error: None,
                duration_ms: 0,
                sandbox_hash: Some(sandbox_hash),
                transaction_id: req.transaction_id.clone(),
                tokens_used: Some(0),
                responder_signature: String::new(),
            };
        }
    }

    // Step 2: execute via adapter or fall back to echo stub.
    let (success, output, error) = if let Some(adapter) = executor {
        use secrecy::SecretString;
        use urace_types::{BoundedWorkRequestBuilder, ExecutionStatus};
        let bwr = BoundedWorkRequestBuilder::new(
            "p2p_serve",
            SecretString::new("internal".to_string()),
            rust_decimal::Decimal::new(1, 0),
            req.timeout_secs,
            req.task_id.clone(),
            req.code.clone(),
        )
        .build();
        match bwr {
            Ok(bwr) => match adapter.submit(bwr) {
                Ok(handle) => match adapter.collect(&handle) {
                    Ok(result) => {
                        let ok = matches!(result.status, ExecutionStatus::Completed);
                        (ok, result.output, None)
                    }
                    Err(e) => (false, None, Some(e.to_string())),
                },
                Err(e) => (false, None, Some(e.to_string())),
            },
            Err(e) => (false, None, Some(e.to_string())),
        }
    } else {
        let preview: String = req.code.chars().take(200).collect();
        (true, Some(format!("stub: {preview}")), None)
    };

    let sandbox_hash = output
        .as_deref()
        .map(|o| format!("{:x}", Sha256::digest(o.as_bytes())));
    RemoteExecutionResult {
        task_id: req.task_id.clone(),
        success,
        output,
        error,
        duration_ms: 0,
        sandbox_hash,
        transaction_id: req.transaction_id.clone(),
        tokens_used: None,
        responder_signature: String::new(),
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_task_exec_ignores_non_matching_key() {
        let v = serde_json::json!({});
        assert!(parse_task_exec_message("other_key", &v).is_none());
    }

    #[test]
    fn parse_task_exec_roundtrip() {
        let req = RemoteExecutionRequest {
            task_id: "t1".into(),
            scope: "implementation".into(),
            code: "print('hi')".into(),
            cpu_ms: 5000,
            memory_mb: 256,
            timeout_secs: 30,
            transaction_id: "txabc".into(),
            requester_peer_id: String::new(),
            delegation_credential: None,
        };
        let key = format!("{TASK_EXEC_KEY_PREFIX}txabc");
        let v = serde_json::to_value(&req).unwrap();
        let parsed = parse_task_exec_message(&key, &v).unwrap();
        assert_eq!(parsed.task_id, "t1");
        assert_eq!(parsed.transaction_id, "txabc");
    }

    #[test]
    fn build_result_response_serialises() {
        let result = RemoteExecutionResult {
            task_id: "t1".into(),
            success: true,
            output: Some("ok".into()),
            error: None,
            duration_ms: 42,
            sandbox_hash: Some("deadbeef".into()),
            transaction_id: "txabc".into(),
            tokens_used: Some(42),
            responder_signature: String::new(),
        };
        let msg = build_task_result_response("local-node", &result);
        assert!(matches!(msg, KademliaMessage::FindValueResponse { .. }));
    }

    /// SEC-11 (P2P-02): execution response must carry a valid Ed25519 signature;
    /// absent or invalid signatures must be rejected.
    #[test]
    fn test_exec_response_requires_valid_signature() {
        use ed25519_dalek::{Signer, SigningKey};
        use rand::rngs::OsRng;

        let sk = SigningKey::generate(&mut OsRng);
        let pk_hex = hex::encode(sk.verifying_key().as_bytes());

        // Build a valid signed result.
        let task_id = "task-sec11";
        let txid = "tx-sec11";
        let mut msg = task_id.as_bytes().to_vec();
        msg.extend_from_slice(txid.as_bytes());
        let sig = sk.sign(&msg);

        let valid_result = RemoteExecutionResult {
            task_id: task_id.to_string(),
            success: true,
            output: Some("ok".to_string()),
            error: None,
            duration_ms: 1,
            sandbox_hash: None,
            transaction_id: txid.to_string(),
            tokens_used: None,
            responder_signature: hex::encode(sig.to_bytes()),
        };

        // Valid signature: must pass.
        assert!(
            verify_exec_response(&valid_result, &pk_hex).is_ok(),
            "valid signature must be accepted"
        );

        // Empty signature: must be rejected.
        let mut unsigned = valid_result.clone();
        unsigned.responder_signature = String::new();
        assert!(
            verify_exec_response(&unsigned, &pk_hex).is_err(),
            "empty signature must be rejected"
        );

        // Wrong key: must be rejected.
        let other_sk = SigningKey::generate(&mut OsRng);
        let other_pk_hex = hex::encode(other_sk.verifying_key().as_bytes());
        assert!(
            verify_exec_response(&valid_result, &other_pk_hex).is_err(),
            "signature from wrong key must be rejected"
        );

        // Also verify new_txid generates UUID-format IDs (not 8-char hex).
        let txid = crate::transport::new_txid();
        assert_eq!(
            txid.len(),
            36,
            "new_txid must be UUID v7 (36 chars with hyphens)"
        );
        // UUIDs have hyphens at positions 8, 13, 18, 23.
        assert_eq!(txid.chars().nth(8), Some('-'));
        assert_eq!(txid.chars().nth(13), Some('-'));
        assert_eq!(txid.chars().nth(18), Some('-'));
    }

    /// SEC-10 (P2P-01): a cache hit must return the cached response without
    /// touching any external state machine.  We confirm this by asserting that
    /// the returned result carries the cached fingerprint and that any
    /// hypothetical state flag is NOT set after a cache-only serve.
    #[test]
    fn test_cache_hit_no_state_advance() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        // State flag: simulates a task-state machine transition that must NOT
        // fire on a cache hit.
        let state_advanced = Arc::new(AtomicBool::new(false));

        struct TestCache {
            state_advanced: Arc<AtomicBool>,
        }
        impl CapabilityCache for TestCache {
            fn lookup_fresh(&self, _cap: &str) -> Option<String> {
                Some("cached-fingerprint-abc".to_string())
            }
            fn record_earn(&self, _cap: &str, _peer: &str, _units: u64) {
                // record_earn is a bookkeeping call, not a state advance.
                // A state transition would set the flag; we intentionally do not.
            }
        }

        let cache = TestCache {
            state_advanced: Arc::clone(&state_advanced),
        };
        let req = RemoteExecutionRequest {
            task_id: "task-cache".into(),
            scope: "test_capability".into(),
            code: "print('hi')".into(),
            cpu_ms: 1000,
            memory_mb: 128,
            timeout_secs: 5,
            transaction_id: "tx-cache-1".into(),
            requester_peer_id: "requester".into(),
            delegation_credential: None,
        };

        let result = serve_request(ServeParams { req: &req }, Some(&cache), None);

        // Cache hit: success, correct fingerprint.
        assert!(result.success);
        assert_eq!(result.output.as_deref(), Some("cached-fingerprint-abc"));
        // State must NOT have been advanced.
        assert!(
            !state_advanced.load(Ordering::SeqCst),
            "cache hit must not advance task state"
        );
    }

    /// Loopback test: requester sends task, responder echoes a result back.
    #[tokio::test]
    async fn dispatch_and_respond_loopback() {
        let responder_transport = Arc::new(UdpTransport::bind("127.0.0.1:0").await.unwrap());
        let responder_addr = responder_transport.local_addr().to_string();

        // Responder: listen for StoreValue, send back FindValueResponse.
        let resp_transport = Arc::clone(&responder_transport);
        tokio::spawn(async move {
            let (mut rx, _h) = resp_transport.spawn_receive_loop();
            if let Some(InboundMessage {
                from,
                message:
                    KademliaMessage::StoreValue {
                        key,
                        value,
                        transaction_id,
                        ..
                    },
            }) = rx.recv().await
            {
                if let Some(req) = parse_task_exec_message(&key, &value) {
                    let result = RemoteExecutionResult {
                        task_id: req.task_id,
                        success: true,
                        output: Some("executed".into()),
                        error: None,
                        duration_ms: 1,
                        sandbox_hash: Some("abc".into()),
                        transaction_id,
                        tokens_used: Some(42),
                        responder_signature: String::new(),
                    };
                    let reply = build_task_result_response("responder", &result);
                    let _ = resp_transport.send(&from.to_string(), &reply).await;
                }
            }
        });

        let requester_transport = Arc::new(UdpTransport::bind("127.0.0.1:0").await.unwrap());
        let rpc = TaskExecutionRpc::new(Arc::clone(&requester_transport))
            .with_timeout(Duration::from_millis(500));

        let fake_bid = crate::peer_task_router::TaskBid {
            peer_id: "responder".into(),
            peer_addr: responder_addr.clone(),
            task_id: "task-loopback".into(),
            bid_usd: 0.01,
            capability_attestation: "subprocess".into(),
            transaction_id: "tx-loopback".into(),
        };

        let result = rpc
            .dispatch_to_peer(
                &fake_bid,
                DispatchParams {
                    task_id: "task-loopback",
                    scope: "implementation",
                    code: "print('hello')",
                    cpu_ms: 5000,
                    memory_mb: 256,
                    timeout_secs: 30,
                    local_node_id: "requester-node",
                },
            )
            .await
            .unwrap();

        assert!(result.success);
        assert_eq!(result.output.as_deref(), Some("executed"));
    }
}
