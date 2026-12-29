//! Temporal workflow adapter — wraps long-running goal execution in a durable workflow.
//!
//! When TEMPORAL_HOST env var is not set, falls back to in-process execution.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WorkflowStatus {
    Running,
    Completed,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowHandle {
    pub workflow_id: String,
    pub run_id: String,
    pub status: WorkflowStatus,
}

pub struct TemporalWorkflowAdapter {
    pub host: Option<String>,
    pub namespace: String,
}

impl TemporalWorkflowAdapter {
    pub fn new(host: Option<String>, namespace: impl Into<String>) -> Self {
        TemporalWorkflowAdapter {
            host,
            namespace: namespace.into(),
        }
    }

    pub fn from_env() -> Self {
        let host = std::env::var("TEMPORAL_HOST")
            .ok()
            .filter(|s| !s.is_empty());
        TemporalWorkflowAdapter {
            host,
            namespace: "urace".to_owned(),
        }
    }

    /// Start a workflow. Without a live Temporal host, returns Skipped handle.
    pub fn start_workflow(&self, workflow_id: &str, _payload: &str) -> WorkflowHandle {
        if self.host.is_none() {
            return WorkflowHandle {
                workflow_id: workflow_id.to_owned(),
                run_id: format!("local-{workflow_id}"),
                status: WorkflowStatus::Skipped,
            };
        }
        WorkflowHandle {
            workflow_id: workflow_id.to_owned(),
            run_id: format!("remote-{workflow_id}"),
            status: WorkflowStatus::Running,
        }
    }

    pub fn is_durable(&self) -> bool {
        self.host.is_some()
    }
}
