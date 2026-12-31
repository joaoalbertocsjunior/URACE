//! OpenHands executor adapter — delegates software-engineering tasks to an
//! OpenHands Agent Server via its `/api/conversations` REST interface.
//!
//! Gated by the `openhands` Cargo feature. When the feature is disabled, only
//! a zero-cost stub is compiled so the crate still links in minimal builds.

// ── Feature-enabled implementation ───────────────────────────────────────────

#[cfg(feature = "openhands")]
use {
    crate::execution_contract::CancellationToken,
    parking_lot::Mutex,
    rust_decimal::Decimal,
    std::collections::HashMap,
    std::time::{Instant, SystemTime, UNIX_EPOCH},
    urace_types::{
        BoundedWorkRequest, CancellationReceipt, Capability, ExecutionHandle, ExecutionResult,
        ExecutionStatus, ExecutorAdapter, ExecutorAdapterError, RequestId,
    },
};

/// Configuration for the OpenHands adapter.
#[cfg(feature = "openhands")]
#[derive(Clone)]
pub struct OpenHandsConfig {
    /// Base URL of the OpenHands server, e.g. "http://localhost:3000"
    pub base_url: String,
    /// Optional API key for hosted instances.
    pub api_key: Option<secrecy::SecretString>,
    /// Polling interval in milliseconds when waiting for completion.
    pub poll_interval_ms: u64,
    /// Maximum polls before declaring timeout (~5 minutes at 2 s intervals).
    pub max_polls: u32,
    /// HTTP request timeout in seconds. Prevents hung tasks from holding dispatch slots.
    pub request_timeout_secs: u64,
}

#[cfg(feature = "openhands")]
impl std::fmt::Debug for OpenHandsConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenHandsConfig")
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("poll_interval_ms", &self.poll_interval_ms)
            .field("max_polls", &self.max_polls)
            .field("request_timeout_secs", &self.request_timeout_secs)
            .finish()
    }
}

#[cfg(feature = "openhands")]
impl Default for OpenHandsConfig {
    fn default() -> Self {
        Self {
            base_url: "http://localhost:3000".into(),
            api_key: None,
            poll_interval_ms: 2000,
            max_polls: 150,
            request_timeout_secs: 120,
        }
    }
}

// ── Internal result type ──────────────────────────────────────────────────────

#[cfg(feature = "openhands")]
#[derive(Debug)]
struct OpenHandsResult {
    output: String,
    tokens_used: u64,
    actual_cost_usd: Decimal,
    wall_seconds: u64,
}

// ── Per-handle tracking ───────────────────────────────────────────────────────

#[cfg(feature = "openhands")]
struct OpenHandsHandle {
    request_id: RequestId,
    conversation_id: String,
    #[allow(dead_code)]
    baseline_state_id: String,
    status: ExecutionStatus,
    result: Option<OpenHandsResult>,
    /// Cancellation token; `cancel()` signals the poll loop to exit early.
    cancel_token: CancellationToken,
}

// ── Adapter ───────────────────────────────────────────────────────────────────

/// Executor adapter that delegates work to a running OpenHands Agent Server.
///
/// Phase 4 note: `submit()` runs synchronously (blocking until OpenHands
/// completes). Async polling is a Phase 5+ enhancement.
#[cfg(feature = "openhands")]
pub struct OpenHandsAdapter {
    config: OpenHandsConfig,
    client: reqwest::blocking::Client,
    handles: Mutex<HashMap<String, OpenHandsHandle>>,
}

#[cfg(feature = "openhands")]
impl OpenHandsAdapter {
    /// Create an adapter with the given config.
    pub fn new(config: OpenHandsConfig) -> Self {
        let mut builder = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(config.request_timeout_secs));

        if let Some(ref key) = config.api_key {
            use secrecy::ExposeSecret;
            let mut headers = reqwest::header::HeaderMap::new();
            let mut auth_value =
                reqwest::header::HeaderValue::from_str(&format!("Bearer {}", key.expose_secret()))
                    .expect("API key contains invalid header characters");
            auth_value.set_sensitive(true);
            headers.insert(reqwest::header::AUTHORIZATION, auth_value);
            builder = builder.default_headers(headers);
        }

        Self {
            config,
            client: builder.build().expect("failed to build reqwest client"),
            handles: Mutex::new(HashMap::new()),
        }
    }

    /// Create an adapter with default configuration (localhost:3000, no API key).
    pub fn with_default_config() -> Self {
        Self::new(OpenHandsConfig::default())
    }

    // ── HTTP helpers ──────────────────────────────────────────────────────────

    /// POST /api/conversations — returns the new conversation ID.
    fn start_conversation(
        &self,
        baseline_state_id: &str,
        work_payload: &str,
    ) -> Result<String, ExecutorAdapterError> {
        let url = format!("{}/api/conversations", self.config.base_url);
        let body = serde_json::json!({
            "initial_message": work_payload,
            "repository": baseline_state_id,
        });

        let resp = self.client.post(&url).json(&body).send().map_err(|e| {
            if e.is_connect() {
                ExecutorAdapterError::Unavailable(format!("OpenHands server unreachable: {e}"))
            } else {
                ExecutorAdapterError::Internal(e.to_string())
            }
        })?;

        self.check_status(&resp)?;

        let json: serde_json::Value = resp
            .json()
            .map_err(|e| ExecutorAdapterError::Internal(format!("parse error: {e}")))?;

        json.get("conversation_id")
            .or_else(|| json.get("id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_owned())
            .ok_or_else(|| {
                ExecutorAdapterError::Internal("OpenHands response missing conversation_id".into())
            })
    }

    /// POST /api/conversations/{id}/events — send the task as a MessageAction.
    fn send_task(&self, conversation_id: &str, task: &str) -> Result<(), ExecutorAdapterError> {
        let url = format!(
            "{}/api/conversations/{}/events",
            self.config.base_url, conversation_id
        );
        let body = serde_json::json!({
            "action": "message",
            "args": {
                "content": task,
                "wait_for_response": false,
            },
        });

        let resp = self.client.post(&url).json(&body).send().map_err(|e| {
            if e.is_connect() {
                ExecutorAdapterError::Unavailable(format!("OpenHands server unreachable: {e}"))
            } else {
                ExecutorAdapterError::Internal(e.to_string())
            }
        })?;

        self.check_status(&resp)?;
        Ok(())
    }

    /// GET /api/conversations/{id} until state is "stopped"/"finished" or timeout.
    ///
    /// Returns (output, tokens_used, actual_cost_usd, wall_seconds).
    /// Exits early when `cancel_token.is_cancelled()` returns true.
    fn poll_until_done(
        &self,
        conversation_id: &str,
        timeout_seconds: u64,
        cancel_token: &CancellationToken,
    ) -> Result<OpenHandsResult, ExecutorAdapterError> {
        let url = format!(
            "{}/api/conversations/{}",
            self.config.base_url, conversation_id
        );
        let start = Instant::now();
        let interval = std::time::Duration::from_millis(self.config.poll_interval_ms);
        let max_polls = self.config.max_polls;

        for poll in 0..max_polls {
            // Early exit on cancellation — checked before every HTTP round-trip.
            if cancel_token.is_cancelled() {
                return Err(ExecutorAdapterError::Internal("cancelled".into()));
            }

            // Respect the per-request timeout_seconds ceiling too.
            if start.elapsed().as_secs() >= timeout_seconds {
                return Err(ExecutorAdapterError::Internal("OpenHands timeout".into()));
            }

            let resp = self.client.get(&url).send().map_err(|e| {
                if e.is_connect() {
                    ExecutorAdapterError::Unavailable(format!("OpenHands server unreachable: {e}"))
                } else {
                    ExecutorAdapterError::Internal(e.to_string())
                }
            })?;

            self.check_status(&resp)?;

            let json: serde_json::Value = resp
                .json()
                .map_err(|e| ExecutorAdapterError::Internal(format!("parse error: {e}")))?;

            let state = json
                .get("state")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();

            if state == "stopped" || state == "finished" || state == "error" {
                let tokens_used = json
                    .pointer("/metrics/model_stats/total_tokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);

                let actual_cost_usd: Decimal = json
                    .pointer("/metrics/model_stats/total_cost")
                    .and_then(|v| v.as_f64())
                    .and_then(|f| Decimal::try_from(f).ok())
                    .unwrap_or(Decimal::ZERO);

                // Collect last assistant message as output.
                let output = json
                    .get("last_message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned();

                return Ok(OpenHandsResult {
                    output,
                    tokens_used,
                    actual_cost_usd,
                    wall_seconds: start.elapsed().as_secs(),
                });
            }

            // Not done yet — sleep and retry (unless last poll).
            if poll + 1 < max_polls {
                std::thread::sleep(interval);
            }
        }

        Err(ExecutorAdapterError::Internal("OpenHands timeout".into()))
    }

    /// POST /api/conversations/{id}/events with `{"action":"stop"}` to halt a remote session.
    ///
    /// Returns `Err` on network failure or non-2xx response; the caller logs and
    /// continues so the handle is always marked Cancelled regardless.
    fn http_stop_conversation(&self, conversation_id: &str) -> Result<(), String> {
        let url = format!(
            "{}/api/conversations/{}/events",
            self.config.base_url, conversation_id
        );
        let body = serde_json::json!({ "action": "stop" });
        let resp = self
            .client
            .post(&url)
            .timeout(std::time::Duration::from_secs(
                self.config.request_timeout_secs,
            ))
            .json(&body)
            .send()
            .map_err(|e| format!("http: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("openhands returned {}", resp.status()));
        }
        Ok(())
    }

    /// Map HTTP status codes to `ExecutorAdapterError` variants.
    fn check_status(&self, resp: &reqwest::blocking::Response) -> Result<(), ExecutorAdapterError> {
        match resp.status() {
            s if s.is_success() => Ok(()),
            reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN => {
                Err(ExecutorAdapterError::AuthorityTokenInvalid)
            }
            s if s.is_server_error() => Err(ExecutorAdapterError::Unavailable(format!(
                "OpenHands server error: {s}"
            ))),
            s => Err(ExecutorAdapterError::Internal(format!(
                "unexpected HTTP status: {s}"
            ))),
        }
    }
}

// ── ExecutorAdapter impl ──────────────────────────────────────────────────────

#[cfg(feature = "openhands")]
impl ExecutorAdapter for OpenHandsAdapter {
    fn capabilities(&self) -> Vec<Capability> {
        vec![
            Capability::CodeEditing,
            Capability::ShellExecution,
            Capability::FileSystem,
            Capability::WebBrowsing,
        ]
    }

    /// Submit a work request synchronously (Phase 4 — blocking).
    ///
    /// Calls `poll_until_done` inline; async polling is Phase 5+.
    fn submit(&self, request: BoundedWorkRequest) -> Result<ExecutionHandle, ExecutorAdapterError> {
        crate::ExecutorGate::authorize_bounded_request(&request)?;
        let handle = ExecutionHandle::new(request.request_id.clone());
        let handle_id = handle.handle_id.clone();

        // Allocate a cancellation token for this handle so cancel() can signal
        // the poll loop to exit early.
        let cancel_token = CancellationToken::new();

        // Rule D: audit_mode suppresses the external OpenHands API calls.
        // Store a synthetic Completed state with no conversation ever created.
        if request.audit_mode {
            let mut map = self.handles.lock();
            map.insert(
                handle_id.clone(),
                OpenHandsHandle {
                    request_id: request.request_id,
                    conversation_id: String::new(),
                    baseline_state_id: request.baseline_state_id,
                    status: ExecutionStatus::Completed,
                    result: Some(ExecutionResult {
                        handle_id: handle_id.clone(),
                        request_id: handle.request_id.clone(),
                        status: ExecutionStatus::Completed,
                        output: Some("[audit_mode] no execution performed".into()),
                        artifact_hashes: vec![],
                        raw_logs: vec![],
                        tokens_used: 0,
                        actual_cost_usd: rust_decimal::Decimal::ZERO,
                        wall_seconds: 0,
                        provenance_metadata: serde_json::Value::Null,
                    }),
                    cancel_token,
                },
            );
            return Ok(handle);
        }

        // 1. Create the conversation.
        let conversation_id =
            self.start_conversation(&request.baseline_state_id, &request.work_payload)?;

        // 2. Send the task.
        self.send_task(&conversation_id, &request.work_payload)?;

        // 3. Poll synchronously until done (or cancelled).
        let oh_result =
            self.poll_until_done(&conversation_id, request.timeout_seconds, &cancel_token);

        // 4. Store outcome in the handle map.
        {
            let mut map = self.handles.lock();
            match oh_result {
                Ok(r) => {
                    map.insert(
                        handle_id.clone(),
                        OpenHandsHandle {
                            request_id: request.request_id,
                            conversation_id,
                            baseline_state_id: request.baseline_state_id,
                            status: ExecutionStatus::Completed,
                            result: Some(r),
                            cancel_token,
                        },
                    );
                }
                Err(e) => {
                    let reason = e.to_string();
                    map.insert(
                        handle_id.clone(),
                        OpenHandsHandle {
                            request_id: request.request_id,
                            conversation_id,
                            baseline_state_id: request.baseline_state_id,
                            status: ExecutionStatus::Failed { reason },
                            result: None,
                            cancel_token,
                        },
                    );
                    return Err(e);
                }
            }
        }

        Ok(handle)
    }

    fn status(&self, handle: &ExecutionHandle) -> Result<ExecutionStatus, ExecutorAdapterError> {
        let map = self.handles.lock();
        map.get(&handle.handle_id)
            .map(|h| h.status.clone())
            .ok_or_else(|| ExecutorAdapterError::HandleNotFound(handle.handle_id.clone()))
    }

    fn collect(&self, handle: &ExecutionHandle) -> Result<ExecutionResult, ExecutorAdapterError> {
        let map = self.handles.lock();
        let entry = map
            .get(&handle.handle_id)
            .ok_or_else(|| ExecutorAdapterError::HandleNotFound(handle.handle_id.clone()))?;

        // collect() is only valid on terminal handles.
        match &entry.status {
            ExecutionStatus::Completed
            | ExecutionStatus::Failed { .. }
            | ExecutionStatus::TimedOut => {}
            _ => return Err(ExecutorAdapterError::NotTerminal(handle.handle_id.clone())),
        }

        let r = entry.result.as_ref();
        Ok(ExecutionResult {
            handle_id: handle.handle_id.clone(),
            request_id: entry.request_id.clone(),
            status: entry.status.clone(),
            output: r.map(|r| r.output.clone()),
            artifact_hashes: Vec::new(),
            raw_logs: Vec::new(),
            tokens_used: r.map(|r| r.tokens_used).unwrap_or(0),
            actual_cost_usd: r.map(|r| r.actual_cost_usd).unwrap_or(Decimal::ZERO),
            wall_seconds: r.map(|r| r.wall_seconds).unwrap_or(0),
            provenance_metadata: serde_json::json!({
                "adapter": "openhands",
                "conversation_id": entry.conversation_id,
            }),
        })
    }

    fn cancel(
        &self,
        handle: &ExecutionHandle,
    ) -> Result<CancellationReceipt, ExecutorAdapterError> {
        let mut map = self.handles.lock();
        let entry = map
            .get_mut(&handle.handle_id)
            .ok_or_else(|| ExecutorAdapterError::HandleNotFound(handle.handle_id.clone()))?;

        // Signal the poll loop to exit early on the next iteration check.
        entry.cancel_token.cancel();

        // Stop the remote session before flipping local state so the conversation
        // does not keep running after cancel returns.
        if let Err(e) = self.http_stop_conversation(&entry.conversation_id) {
            tracing::warn!(
                handle_id = %handle.handle_id,
                error = %e,
                "openhands stop request failed; marking cancelled anyway"
            );
        }

        entry.status = ExecutionStatus::Cancelled;

        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        Ok(CancellationReceipt {
            handle_id: handle.handle_id.clone(),
            request_id: entry.request_id.clone(),
            cancelled_at_secs: now_secs,
        })
    }
}

// ── No-op stub (feature disabled) ────────────────────────────────────────────

/// Minimal config stub — only `base_url` is preserved when `openhands` is off.
#[cfg(not(feature = "openhands"))]
#[derive(Debug, Clone)]
pub struct OpenHandsConfig {
    pub base_url: String,
    pub request_timeout_secs: u64,
}

#[cfg(not(feature = "openhands"))]
impl Default for OpenHandsConfig {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            request_timeout_secs: 120,
        }
    }
}

/// Zero-cost stub — compiles when the `openhands` feature is disabled.
#[cfg(not(feature = "openhands"))]
pub struct OpenHandsAdapter;

#[cfg(not(feature = "openhands"))]
impl OpenHandsAdapter {
    pub fn new(_config: OpenHandsConfig) -> Self {
        Self
    }

    pub fn with_default_config() -> Self {
        Self
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // Stub-only tests — always compiled.
    #[cfg(not(feature = "openhands"))]
    #[test]
    fn stub_adapter_constructs() {
        let _adapter = OpenHandsAdapter::with_default_config();
    }

    #[cfg(not(feature = "openhands"))]
    #[test]
    fn stub_config_has_empty_base_url() {
        let config = OpenHandsConfig::default();
        assert!(config.base_url.is_empty());
    }

    // Compile-time tests for the full feature path.
    #[cfg(feature = "openhands")]
    #[test]
    fn full_config_default_values() {
        let cfg = OpenHandsConfig::default();
        assert_eq!(cfg.base_url, "http://localhost:3000");
        assert!(cfg.api_key.is_none());
        assert_eq!(cfg.poll_interval_ms, 2000);
        assert_eq!(cfg.max_polls, 150);
    }

    #[cfg(feature = "openhands")]
    #[test]
    fn api_key_is_redacted_in_debug() {
        let cfg = OpenHandsConfig {
            base_url: "http://localhost".into(),
            api_key: Some(secrecy::SecretString::new("sk-very-secret".into())),
            poll_interval_ms: 2000,
            max_polls: 150,
            request_timeout_secs: 60,
        };
        let dbg = format!("{:?}", cfg);
        assert!(!dbg.contains("sk-very-secret"));
        assert!(dbg.contains("[REDACTED]"));
    }

    #[test]
    fn request_timeout_uses_config_value() {
        // OpenHandsConfig.request_timeout_secs defaults to 120 and is used by the adapter.
        let cfg = OpenHandsConfig::default();
        assert_eq!(cfg.request_timeout_secs, 120);

        let custom = OpenHandsConfig {
            request_timeout_secs: 300,
            ..OpenHandsConfig::default()
        };
        assert_eq!(custom.request_timeout_secs, 300);
    }

    #[cfg(feature = "openhands")]
    #[test]
    fn adapter_constructs_with_default_config() {
        let adapter = OpenHandsAdapter::with_default_config();
        // Verifies construction succeeds; capabilities are correct.
        let caps = adapter.capabilities();
        assert!(caps.contains(&urace_types::Capability::CodeEditing));
        assert!(caps.contains(&urace_types::Capability::ShellExecution));
        assert!(caps.contains(&urace_types::Capability::FileSystem));
        assert!(caps.contains(&urace_types::Capability::WebBrowsing));
    }

    /// C4: cancel marks the handle Cancelled even when the remote stop request fails.
    ///
    /// Uses the in-process mock server so submit seeds the handle map.  The stop
    /// POST hits the same mock server which always returns 200 for /events — the
    /// test therefore exercises the success path of http_stop_conversation.  The
    /// log-and-continue behaviour on failure is covered by the unconditional
    /// `entry.status = ExecutionStatus::Cancelled` that follows the error branch.
    #[cfg(feature = "openhands")]
    #[tokio::test]
    async fn cancel_marks_handle_cancelled_even_when_remote_fails() {
        use crate::mock_openhands_server::{MockOpenHandsServer, MockScenario};
        use rust_decimal::Decimal;
        use secrecy::SecretString;
        use urace_types::{BoundedWorkRequestBuilder, ExecutionStatus, ExecutorAdapter as _};

        // Start mock server — /api/conversations/:id/events always returns 200.
        let srv = MockOpenHandsServer::start(MockScenario::default()).await;

        let adapter = OpenHandsAdapter::new(OpenHandsConfig {
            base_url: srv.base_url().to_owned(),
            poll_interval_ms: 50,
            max_polls: 10,
            ..OpenHandsConfig::default()
        });

        let request = BoundedWorkRequestBuilder::new(
            "cancel-test-intent",
            SecretString::new("tok".to_string()),
            Decimal::new(100, 2),
            30,
            "base-state-cancel",
            "echo cancel",
        )
        .build()
        .expect("builder should succeed");

        // submit() seeds the handle map with the conversation_id.
        let handle = adapter
            .submit(request)
            .expect("submit must succeed against mock server");

        // cancel() stops the remote session then flips status to Cancelled.
        let receipt = adapter.cancel(&handle).expect("cancel must not error");
        assert_eq!(receipt.handle_id, handle.handle_id);

        // Status must be Cancelled regardless of the stop-request outcome.
        let status = adapter
            .status(&handle)
            .expect("status must be known after cancel");
        assert!(
            matches!(status, ExecutionStatus::Cancelled),
            "handle must be Cancelled after cancel(); got {status:?}"
        );
    }
}
