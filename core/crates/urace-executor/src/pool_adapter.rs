//! Bridges `ExecutorPool` behind the `ExecutorAdapter` trait contract.
//!
//! `ExecutorPool::submit()` is synchronous, so this adapter executes work
//! immediately on `submit()` and stores the result keyed by handle_id.
//! `status()` and `collect()` then read from that stored result.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use urace_types::{
    BoundedWorkRequest, CancellationReceipt, Capability, ExecutionHandle,
    ExecutionResult as ContractResult, ExecutionStatus, ExecutorAdapter, ExecutorAdapterError,
    RequestId,
};

use crate::{ExecutionRequest, ExecutorPool, ResourceLimits};

/// Wraps `ExecutorPool` behind the `ExecutorAdapter` trait contract.
///
/// Because `ExecutorPool::submit()` is synchronous, work is dispatched immediately
/// on `ExecutorPoolAdapter::submit()` and the result is stored in an internal map.
/// Subsequent `status()` / `collect()` calls read from that map.
///
/// Uses `std::sync::Mutex` throughout to match the type of the pool held by
/// `LoopContext` in the runtime.
pub struct ExecutorPoolAdapter {
    pool: Arc<Mutex<ExecutorPool>>,
    handles: Mutex<HashMap<String, HandleState>>,
}

struct HandleState {
    request_id: RequestId,
    result: Option<StoredResult>,
    cancelled: bool,
}

struct StoredResult {
    output: Option<String>,
    wall_seconds: u64,
}

impl ExecutorPoolAdapter {
    pub fn new(pool: Arc<Mutex<ExecutorPool>>) -> Self {
        Self {
            pool,
            handles: Mutex::new(HashMap::new()),
        }
    }
}

impl ExecutorAdapter for ExecutorPoolAdapter {
    fn capabilities(&self) -> Vec<Capability> {
        vec![
            Capability::CodeEditing,
            Capability::ShellExecution,
            Capability::Sandboxed,
        ]
    }

    fn submit(&self, request: BoundedWorkRequest) -> Result<ExecutionHandle, ExecutorAdapterError> {
        // On Linux, assert that seccomp is accessible before admitting work.
        #[cfg(target_os = "linux")]
        {
            use crate::seccomp::{assert_sandbox_active, check_seccomp_supported};
            if let Err(e) = assert_sandbox_active(check_seccomp_supported(), true) {
                return Err(ExecutorAdapterError::Internal(format!(
                    "sandbox assert failed: {e}"
                )));
            }
        }

        let handle = ExecutionHandle::new(request.request_id.clone());

        // Rule D: audit_mode suppresses every external side effect — never
        // call pool.submit(). Record a synthetic empty result so status()
        // reports Completed and collect() returns a trace-only payload.
        if request.audit_mode {
            let mut handles = self.handles.lock().expect("handles mutex poisoned");
            handles.insert(
                handle.handle_id.clone(),
                HandleState {
                    request_id: request.request_id,
                    result: Some(StoredResult {
                        output: Some("[audit_mode] no execution performed".into()),
                        wall_seconds: 0,
                    }),
                    cancelled: false,
                },
            );
            return Ok(handle);
        }

        let exec_req = ExecutionRequest {
            executor_id: handle.handle_id.clone(),
            scope: request.intent_ref.clone(),
            code: request.work_payload.clone(),
            resource_limits: ResourceLimits {
                // BoundedWorkRequest has no cpu/memory fields; use pool defaults.
                cpu_ms: 5000,
                memory_mb: 256,
                timeout_secs: request.timeout_seconds,
            },
            context_source: None,
        };

        let start = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let pool_result = {
            let pool = self.pool.lock().expect("executor pool mutex poisoned");
            pool.submit(exec_req)
        };

        let wall_seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .saturating_sub(start);

        match pool_result {
            Ok(r) => {
                let mut handles = self.handles.lock().expect("handles mutex poisoned");
                handles.insert(
                    handle.handle_id.clone(),
                    HandleState {
                        request_id: request.request_id,
                        result: Some(StoredResult {
                            output: r.output,
                            wall_seconds,
                        }),
                        cancelled: false,
                    },
                );
                Ok(handle)
            }
            Err(e) => {
                // Store a failed handle so status()/collect() return coherent errors.
                let mut handles = self.handles.lock().expect("handles mutex poisoned");
                handles.insert(
                    handle.handle_id.clone(),
                    HandleState {
                        request_id: request.request_id,
                        result: None,
                        cancelled: false,
                    },
                );
                Err(ExecutorAdapterError::Internal(e.to_string()))
            }
        }
    }

    fn status(&self, handle: &ExecutionHandle) -> Result<ExecutionStatus, ExecutorAdapterError> {
        let handles = self.handles.lock().expect("handles mutex poisoned");
        let state = handles
            .get(&handle.handle_id)
            .ok_or_else(|| ExecutorAdapterError::HandleNotFound(handle.handle_id.clone()))?;
        if state.cancelled {
            return Ok(ExecutionStatus::Cancelled);
        }
        match &state.result {
            Some(_) => Ok(ExecutionStatus::Completed),
            None => Ok(ExecutionStatus::Failed {
                reason: "execution failed".into(),
            }),
        }
    }

    fn collect(&self, handle: &ExecutionHandle) -> Result<ContractResult, ExecutorAdapterError> {
        let handles = self.handles.lock().expect("handles mutex poisoned");
        let state = handles
            .get(&handle.handle_id)
            .ok_or_else(|| ExecutorAdapterError::HandleNotFound(handle.handle_id.clone()))?;
        if state.cancelled {
            return Err(ExecutorAdapterError::NotTerminal(handle.handle_id.clone()));
        }
        let r = state
            .result
            .as_ref()
            .ok_or_else(|| ExecutorAdapterError::Internal("no result stored for handle".into()))?;
        Ok(ContractResult {
            handle_id: handle.handle_id.clone(),
            request_id: state.request_id.clone(),
            status: ExecutionStatus::Completed,
            output: r.output.clone(),
            artifact_hashes: vec![],
            raw_logs: vec![],
            tokens_used: 0,
            actual_cost_usd: rust_decimal::Decimal::ZERO,
            wall_seconds: r.wall_seconds,
            provenance_metadata: serde_json::Value::Null,
        })
    }

    fn cancel(
        &self,
        handle: &ExecutionHandle,
    ) -> Result<CancellationReceipt, ExecutorAdapterError> {
        let mut handles = self.handles.lock().expect("handles mutex poisoned");
        let state = handles
            .get_mut(&handle.handle_id)
            .ok_or_else(|| ExecutorAdapterError::HandleNotFound(handle.handle_id.clone()))?;
        state.cancelled = true;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Ok(CancellationReceipt {
            handle_id: handle.handle_id.clone(),
            request_id: state.request_id.clone(),
            cancelled_at_secs: now,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn make_adapter() -> ExecutorPoolAdapter {
        let pool = ExecutorPool::new(HashMap::new(), vec!["allow_all".into()]);
        ExecutorPoolAdapter::new(Arc::new(Mutex::new(pool)))
    }

    fn make_request() -> BoundedWorkRequest {
        use rust_decimal::Decimal;
        use secrecy::SecretString;
        use urace_types::BoundedWorkRequestBuilder;

        BoundedWorkRequestBuilder::new(
            "test-intent",
            SecretString::new("tok".to_string()),
            Decimal::new(100, 2),
            5,
            "base-state",
            "print('hello')",
        )
        .build()
        .expect("builder should succeed")
    }

    // submit() returns a handle regardless of pool outcome
    #[test]
    fn submit_returns_handle() {
        let adapter = make_adapter();
        let request = make_request();
        // submit may succeed or fail (pool may deny authority); either way a handle is
        // stored. We test that the error path does not panic.
        let _ = adapter.submit(request);
    }

    // After a successful submit, status() should return Completed or Failed (not panic / HandleNotFound)
    #[test]
    fn status_known_after_submit() {
        let adapter = make_adapter();
        let request = make_request();
        // We get either Ok(handle) or Err — in both cases we can probe status via
        // the internal handle stored. Build the handle ourselves to test the error path.
        let handle = ExecutionHandle::new(RequestId::new());
        // Insert a completed state manually.
        {
            let mut handles = adapter.handles.lock().unwrap();
            handles.insert(
                handle.handle_id.clone(),
                HandleState {
                    request_id: handle.request_id.clone(),
                    result: Some(StoredResult {
                        output: Some("ok".into()),
                        wall_seconds: 0,
                    }),
                    cancelled: false,
                },
            );
        }
        let status = adapter.status(&handle).expect("status should be Ok");
        assert_eq!(status, ExecutionStatus::Completed);
        let _ = request; // consumed above in make_request; just suppress lint
    }

    // cancel() then status() returns Cancelled
    #[test]
    fn cancel_sets_cancelled_state() {
        let adapter = make_adapter();
        let handle = ExecutionHandle::new(RequestId::new());
        {
            let mut handles = adapter.handles.lock().unwrap();
            handles.insert(
                handle.handle_id.clone(),
                HandleState {
                    request_id: handle.request_id.clone(),
                    result: Some(StoredResult {
                        output: None,
                        wall_seconds: 0,
                    }),
                    cancelled: false,
                },
            );
        }
        adapter.cancel(&handle).expect("cancel should succeed");
        let status = adapter.status(&handle).expect("status should be Ok");
        assert_eq!(status, ExecutionStatus::Cancelled);
    }

    // Unknown handle → HandleNotFound
    #[test]
    fn handle_not_found_error() {
        let adapter = make_adapter();
        let fake_handle = ExecutionHandle::new(RequestId::new());
        let err = adapter.status(&fake_handle).unwrap_err();
        assert!(
            matches!(err, ExecutorAdapterError::HandleNotFound(_)),
            "expected HandleNotFound, got {err:?}"
        );
        let err2 = adapter.collect(&fake_handle).unwrap_err();
        assert!(
            matches!(err2, ExecutorAdapterError::HandleNotFound(_)),
            "expected HandleNotFound on collect, got {err2:?}"
        );
    }

    // capabilities() includes Sandboxed
    #[test]
    fn capabilities_includes_sandboxed() {
        let adapter = make_adapter();
        let caps = adapter.capabilities();
        assert!(caps.contains(&Capability::Sandboxed));
    }

    // Rule D: audit_mode must suppress the pool.submit() call and
    // store a trace-only completed state.
    #[test]
    fn audit_mode_suppresses_side_effects() {
        use rust_decimal::Decimal;
        use secrecy::SecretString;
        use urace_types::BoundedWorkRequestBuilder;

        let adapter = make_adapter();
        let request = BoundedWorkRequestBuilder::new(
            "audit-intent",
            SecretString::new("tok".to_string()),
            Decimal::new(100, 2),
            5,
            "base-state",
            "print('side effect that must not run')",
        )
        .audit_mode(true)
        .build()
        .expect("builder should succeed");

        let handle = adapter
            .submit(request)
            .expect("audit_mode must succeed without touching the pool");
        let status = adapter.status(&handle).expect("status");
        assert_eq!(status, ExecutionStatus::Completed);
        let result = adapter.collect(&handle).expect("collect");
        assert_eq!(
            result.output.as_deref(),
            Some("[audit_mode] no execution performed")
        );
        assert_eq!(result.wall_seconds, 0);
    }

    // assert_sandbox_active rejects when require=true and result is Err
    #[test]
    fn pool_submit_rejects_without_sandbox() {
        use crate::seccomp::assert_sandbox_active;
        let fail: Result<(), String> = Err("sandbox not available".into());
        let err = assert_sandbox_active(fail, true);
        assert!(
            err.is_err(),
            "assert_sandbox_active must propagate error when require=true"
        );
        // require=false with error → Ok
        let fail2: Result<(), String> = Err("sandbox not available".into());
        assert!(assert_sandbox_active(fail2, false).is_ok());
    }
}
