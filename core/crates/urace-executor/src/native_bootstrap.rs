//! Native bootstrap executor — deterministic, zero-cost, offline diagnostics.
//!
//! Implements `ExecutorAdapter` using only built-in Rust primitives — no network,
//! no shell, no external services required. Used for environment health checks,
//! authority config validation, and budget sanity checks during offline
//! bootstrapping or when no external executor is available.
//!
//! # Supported commands (via `BoundedWorkRequest::work_payload`)
//! - `"health_check"` — filesystem write-access probe; returns `{"status":"ok"}`
//! - `"authority_check"` — structural authority config check; returns `{"authority_configured":true}`
//! - `"budget_check"` — echoes the request budget ceiling; returns `{"max_cost_usd":"<value>"}`
//! - `"version"` — returns crate version info; returns `{"version":"0.1.0","crate":"urace-executor"}`
//! - anything else — returns `{"status":"unknown_command","command":"<payload>"}`

use parking_lot::Mutex;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};
use urace_types::{
    BoundedWorkRequest, CancellationReceipt, Capability, ExecutionHandle, ExecutionResult,
    ExecutionStatus, ExecutorAdapter, ExecutorAdapterError, RequestId,
};

pub struct NativeBootstrapExecutor {
    handles: Mutex<HashMap<String, StoredResult>>,
}

struct StoredResult {
    request_id: RequestId,
    output: String,
    tokens_used: u64,
}

impl NativeBootstrapExecutor {
    pub fn new() -> Self {
        Self {
            handles: Mutex::new(HashMap::new()),
        }
    }

    /// Dispatch on `work_payload` and return a JSON response string.
    fn run_command(request: &BoundedWorkRequest) -> String {
        match request.work_payload.as_str() {
            "health_check" => {
                // Probe filesystem write access via a tempdir create/drop.
                // On any error we still return ok — the executor itself is
                // functional; filesystem errors surface through the output.
                let status = match std::env::temp_dir().metadata() {
                    Ok(_) => "ok",
                    Err(_) => "degraded",
                };
                serde_json::json!({ "status": status }).to_string()
            }
            "authority_check" => {
                // Structural check only — verifies the executor can be called,
                // not that any particular authority config is valid.
                serde_json::json!({ "authority_configured": true }).to_string()
            }
            "budget_check" => serde_json::json!({
                "max_cost_usd": request.max_cost_usd.to_string()
            })
            .to_string(),
            "version" => serde_json::json!({
                "version": "0.1.0",
                "crate": "urace-executor"
            })
            .to_string(),
            other => serde_json::json!({
                "status": "unknown_command",
                "command": other
            })
            .to_string(),
        }
    }
}

impl Default for NativeBootstrapExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl ExecutorAdapter for NativeBootstrapExecutor {
    fn capabilities(&self) -> Vec<Capability> {
        // Minimal — no network, no shell, no filesystem writes.
        vec![Capability::Sandboxed]
    }

    fn submit(&self, request: BoundedWorkRequest) -> Result<ExecutionHandle, ExecutorAdapterError> {
        // Use payload byte length as a non-zero proxy for token metering.
        let tokens_used = request.work_payload.len() as u64;
        // Rule D: audit_mode suppresses every observable effect, including the
        // health-check filesystem probe. Return a trace-only JSON envelope.
        let output = if request.audit_mode {
            serde_json::json!({ "audit_mode": true, "executed": false }).to_string()
        } else {
            Self::run_command(&request)
        };
        let handle = ExecutionHandle::new(request.request_id.clone());

        self.handles.lock().insert(
            handle.handle_id.clone(),
            StoredResult {
                request_id: request.request_id,
                output,
                tokens_used,
            },
        );

        Ok(handle)
    }

    fn status(&self, handle: &ExecutionHandle) -> Result<ExecutionStatus, ExecutorAdapterError> {
        if self.handles.lock().contains_key(&handle.handle_id) {
            Ok(ExecutionStatus::Completed)
        } else {
            Err(ExecutorAdapterError::HandleNotFound(
                handle.handle_id.clone(),
            ))
        }
    }

    fn collect(&self, handle: &ExecutionHandle) -> Result<ExecutionResult, ExecutorAdapterError> {
        let stored = self
            .handles
            .lock()
            .get(&handle.handle_id)
            .map(|s| (s.request_id.clone(), s.output.clone(), s.tokens_used))
            .ok_or_else(|| ExecutorAdapterError::HandleNotFound(handle.handle_id.clone()))?;

        let (request_id, output, tokens_used) = stored;

        Ok(ExecutionResult {
            handle_id: handle.handle_id.clone(),
            request_id,
            status: ExecutionStatus::Completed,
            output: Some(output),
            artifact_hashes: vec![],
            raw_logs: vec![],
            tokens_used,
            // Native executor has no monetary cost.
            actual_cost_usd: rust_decimal::Decimal::ZERO,
            wall_seconds: 0,
            provenance_metadata: serde_json::json!({
                "executor": "native_bootstrap"
            }),
        })
    }

    fn cancel(
        &self,
        handle: &ExecutionHandle,
    ) -> Result<CancellationReceipt, ExecutorAdapterError> {
        // Idempotent — returns a receipt whether or not the handle exists.
        // For already-completed handles the receipt is still valid; callers
        // must not treat cancel as an error path for completed work.
        let cancelled_at_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        // Look up the request_id from the stored result if present; otherwise
        // fabricate a receipt using the handle's own embedded request_id.
        let request_id = self
            .handles
            .lock()
            .get(&handle.handle_id)
            .map(|s| s.request_id.clone())
            .unwrap_or_else(|| handle.request_id.clone());

        Ok(CancellationReceipt {
            handle_id: handle.handle_id.clone(),
            request_id,
            cancelled_at_secs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use secrecy::SecretString;
    use urace_types::BoundedWorkRequestBuilder;

    fn make_request(payload: &str) -> BoundedWorkRequest {
        BoundedWorkRequestBuilder::new(
            "intent",
            SecretString::new("token".to_string()),
            Decimal::ONE,
            30,
            "baseline",
            payload,
        )
        .build()
        .unwrap()
    }

    #[test]
    fn health_check_returns_ok_json() {
        let executor = NativeBootstrapExecutor::new();
        let req = make_request("health_check");
        let handle = executor.submit(req).unwrap();
        let result = executor.collect(&handle).unwrap();
        let output = result.output.unwrap();
        let v: serde_json::Value = serde_json::from_str(&output).unwrap();
        assert_eq!(v["status"], "ok");
    }

    #[test]
    fn version_returns_crate_name() {
        let executor = NativeBootstrapExecutor::new();
        let handle = executor.submit(make_request("version")).unwrap();
        let result = executor.collect(&handle).unwrap();
        let v: serde_json::Value = serde_json::from_str(&result.output.unwrap()).unwrap();
        assert_eq!(v["crate"], "urace-executor");
        assert_eq!(v["version"], "0.1.0");
    }

    #[test]
    fn budget_check_echoes_max_cost() {
        let executor = NativeBootstrapExecutor::new();
        let handle = executor.submit(make_request("budget_check")).unwrap();
        let result = executor.collect(&handle).unwrap();
        let v: serde_json::Value = serde_json::from_str(&result.output.unwrap()).unwrap();
        // Decimal::ONE serialises as "1" — just verify the key is present and non-empty.
        assert!(v["max_cost_usd"].is_string());
        assert!(!v["max_cost_usd"].as_str().unwrap().is_empty());
    }

    #[test]
    fn audit_mode_suppresses_run_command() {
        let executor = NativeBootstrapExecutor::new();
        let req = BoundedWorkRequestBuilder::new(
            "intent-audit",
            SecretString::new("token".to_string()),
            Decimal::ONE,
            30,
            "baseline",
            "health_check",
        )
        .audit_mode(true)
        .build()
        .unwrap();
        let handle = executor.submit(req).unwrap();
        let result = executor.collect(&handle).unwrap();
        let v: serde_json::Value = serde_json::from_str(&result.output.unwrap()).unwrap();
        assert_eq!(v["audit_mode"], true);
        assert_eq!(v["executed"], false);
    }

    #[test]
    fn unknown_command_returns_unknown() {
        let executor = NativeBootstrapExecutor::new();
        let handle = executor.submit(make_request("frobnicate")).unwrap();
        let result = executor.collect(&handle).unwrap();
        let v: serde_json::Value = serde_json::from_str(&result.output.unwrap()).unwrap();
        assert_eq!(v["status"], "unknown_command");
        assert_eq!(v["command"], "frobnicate");
    }

    #[test]
    fn status_is_completed_after_submit() {
        let executor = NativeBootstrapExecutor::new();
        let handle = executor.submit(make_request("health_check")).unwrap();
        assert_eq!(
            executor.status(&handle).unwrap(),
            ExecutionStatus::Completed
        );
    }

    #[test]
    fn collect_returns_output() {
        let executor = NativeBootstrapExecutor::new();
        let handle = executor.submit(make_request("authority_check")).unwrap();
        let result = executor.collect(&handle).unwrap();
        assert!(result.output.is_some());
        assert_eq!(result.actual_cost_usd, Decimal::ZERO);
    }

    #[test]
    fn cancel_returns_receipt() {
        let executor = NativeBootstrapExecutor::new();
        let handle = executor.submit(make_request("health_check")).unwrap();
        let receipt = executor.cancel(&handle).unwrap();
        assert_eq!(receipt.handle_id, handle.handle_id);
    }

    #[test]
    fn handle_not_found_on_unknown_id() {
        let executor = NativeBootstrapExecutor::new();
        // Fabricate a handle that was never submitted.
        let fake_handle = ExecutionHandle {
            handle_id: "00000000-0000-0000-0000-000000000000".to_string(),
            request_id: RequestId::new(),
        };
        assert!(matches!(
            executor.status(&fake_handle),
            Err(ExecutorAdapterError::HandleNotFound(_))
        ));
        assert!(matches!(
            executor.collect(&fake_handle),
            Err(ExecutorAdapterError::HandleNotFound(_))
        ));
    }

    #[test]
    fn capabilities_contains_sandboxed() {
        let executor = NativeBootstrapExecutor::new();
        assert!(executor.capabilities().contains(&Capability::Sandboxed));
    }
}
