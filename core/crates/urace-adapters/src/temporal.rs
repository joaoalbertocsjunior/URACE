//! Temporal workflow adapter — Tier 2 lifecycle durability.
//! Feature flag: `temporal`

use thiserror::Error;

#[derive(Debug, Error)]
pub enum TemporalAdapterError {
    #[error("Temporal adapter not enabled — compile with feature 'temporal'")]
    NotEnabled,
    #[error("connection failed: {0}")]
    ConnectionFailed(String),
    #[error("workflow {0} not found")]
    WorkflowNotFound(String),
}

/// Wraps an outer lifecycle execution in a Temporal workflow for crash recovery.
pub trait LifecycleDurabilityAdapter: Send + Sync {
    /// Start a durable lifecycle workflow. Returns a workflow run ID.
    fn start_workflow(
        &self,
        lifecycle_id: &str,
        payload: &str,
    ) -> Result<String, TemporalAdapterError>;
    /// Signal a running workflow with an event.
    fn signal_workflow(
        &self,
        run_id: &str,
        signal: &str,
        payload: &str,
    ) -> Result<(), TemporalAdapterError>;
    /// Query the current status of a workflow.
    fn query_status(&self, run_id: &str) -> Result<String, TemporalAdapterError>;
    /// Cancel a workflow cleanly.
    fn cancel_workflow(&self, run_id: &str) -> Result<(), TemporalAdapterError>;
}

/// No-op implementation — returns `NotEnabled` for all calls.
pub struct NoOpLifecycleDurabilityAdapter;

impl LifecycleDurabilityAdapter for NoOpLifecycleDurabilityAdapter {
    fn start_workflow(
        &self,
        _lifecycle_id: &str,
        _payload: &str,
    ) -> Result<String, TemporalAdapterError> {
        Err(TemporalAdapterError::NotEnabled)
    }
    fn signal_workflow(
        &self,
        _run_id: &str,
        _signal: &str,
        _payload: &str,
    ) -> Result<(), TemporalAdapterError> {
        Err(TemporalAdapterError::NotEnabled)
    }
    fn query_status(&self, _run_id: &str) -> Result<String, TemporalAdapterError> {
        Err(TemporalAdapterError::NotEnabled)
    }
    fn cancel_workflow(&self, _run_id: &str) -> Result<(), TemporalAdapterError> {
        Err(TemporalAdapterError::NotEnabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_op_temporal_returns_not_enabled() {
        let adapter = NoOpLifecycleDurabilityAdapter;
        assert!(matches!(
            adapter.start_workflow("lc-1", "{}"),
            Err(TemporalAdapterError::NotEnabled)
        ));
        assert!(matches!(
            adapter.signal_workflow("run-1", "tick", "{}"),
            Err(TemporalAdapterError::NotEnabled)
        ));
        assert!(matches!(
            adapter.query_status("run-1"),
            Err(TemporalAdapterError::NotEnabled)
        ));
        assert!(matches!(
            adapter.cancel_workflow("run-1"),
            Err(TemporalAdapterError::NotEnabled)
        ));
    }
}
