//! Distributed inference and sub-workflow adapters — Tier 3 optional.
//! Feature flags: `mesh_llm`, `langgraph`

use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum InferenceAdapterError {
    #[error("inference adapter not enabled")]
    NotEnabled,
    #[error("inference request failed: {0}")]
    RequestFailed(String),
    #[error("model {0} not available")]
    ModelUnavailable(String),
}

/// OpenAI-compatible endpoint adapter for private mesh inference (Mesh-LLM).
pub trait MeshLLMAdapter: Send + Sync {
    /// Submit a completion request to the mesh inference network.
    fn complete(
        &self,
        model: &str,
        messages: &[Value],
        max_tokens: u32,
    ) -> Result<String, InferenceAdapterError>;
}

/// No-op implementation — returns `NotEnabled` for all calls.
pub struct NoOpMeshLLMAdapter;

impl MeshLLMAdapter for NoOpMeshLLMAdapter {
    fn complete(
        &self,
        _model: &str,
        _messages: &[Value],
        _max_tokens: u32,
    ) -> Result<String, InferenceAdapterError> {
        Err(InferenceAdapterError::NotEnabled)
    }
}

#[derive(Debug, Error)]
pub enum WorkflowAdapterError {
    #[error("workflow adapter not enabled")]
    NotEnabled,
    #[error("workflow execution failed: {0}")]
    ExecutionFailed(String),
}

/// LangGraph-compatible multi-step sub-workflow adapter.
pub trait SubWorkflowAdapter: Send + Sync {
    /// Execute a graph-defined workflow against an initial state. Returns final state.
    fn run_graph(
        &self,
        graph_definition: &Value,
        initial_state: &Value,
    ) -> Result<Value, WorkflowAdapterError>;
}

/// No-op implementation — returns `NotEnabled` for all calls.
pub struct NoOpSubWorkflowAdapter;

impl SubWorkflowAdapter for NoOpSubWorkflowAdapter {
    fn run_graph(
        &self,
        _graph_definition: &Value,
        _initial_state: &Value,
    ) -> Result<Value, WorkflowAdapterError> {
        Err(WorkflowAdapterError::NotEnabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn no_op_mesh_llm_returns_not_enabled() {
        let adapter = NoOpMeshLLMAdapter;
        let msgs = vec![json!({"role": "user", "content": "hi"})];
        assert!(matches!(
            adapter.complete("gpt-4o", &msgs, 128),
            Err(InferenceAdapterError::NotEnabled)
        ));
    }

    #[test]
    fn no_op_langgraph_returns_not_enabled() {
        let adapter = NoOpSubWorkflowAdapter;
        let graph = json!({"nodes": []});
        let state = json!({});
        assert!(matches!(
            adapter.run_graph(&graph, &state),
            Err(WorkflowAdapterError::NotEnabled)
        ));
    }
}
