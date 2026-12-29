//! Cycle 38 — Mesh-LLM + LangGraph + Olas adapter tests (Sprints 267–269).

use urace_adapters::langgraph::{
    AgentGraph, GraphEdge, GraphNode, GraphRunStatus, LangGraphAdapter,
};
use urace_adapters::mesh_llm::{InferenceRequest, MeshLlmAdapter};
use urace_adapters::olas::{OlasAdapter, OlasStatus};

// ── MeshLlmAdapter ────────────────────────────────────────────────────────────

#[test]
fn mesh_llm_stub_when_no_endpoint() {
    let adapter = MeshLlmAdapter::new(None);
    assert!(adapter.is_stub());
}

#[test]
fn mesh_llm_infer_returns_stub_response() {
    let adapter = MeshLlmAdapter::new(None);
    let req = InferenceRequest {
        model: "claude-3".to_string(),
        prompt: "hello world".to_string(),
        max_tokens: 100,
    };
    let resp = adapter.infer(&req);
    assert_eq!(resp.model, "claude-3");
    assert!(resp.content.contains("mesh-llm stub"));
    assert!(!resp.from_cache);
}

#[test]
fn mesh_llm_tokens_used_proportional_to_prompt() {
    let adapter = MeshLlmAdapter::new(None);
    let req = InferenceRequest {
        model: "gpt-4".to_string(),
        prompt: "a".repeat(40),
        max_tokens: 50,
    };
    let resp = adapter.infer(&req);
    assert_eq!(resp.tokens_used, 10);
}

// ── LangGraphAdapter ──────────────────────────────────────────────────────────

#[test]
fn langgraph_stub_when_no_endpoint() {
    let adapter = LangGraphAdapter::new(None);
    assert!(adapter.is_stub());
}

#[test]
fn langgraph_run_completes_all_nodes() {
    let adapter = LangGraphAdapter::new(None);
    let graph = AgentGraph {
        nodes: vec![
            GraphNode {
                id: "n1".into(),
                agent_type: "planner".into(),
            },
            GraphNode {
                id: "n2".into(),
                agent_type: "executor".into(),
            },
        ],
        edges: vec![GraphEdge {
            from: "n1".into(),
            to: "n2".into(),
        }],
    };
    let result = adapter.run(&graph);
    assert_eq!(result.status, GraphRunStatus::Completed);
    assert_eq!(result.node_outputs.len(), 2);
}

#[test]
fn langgraph_node_outputs_keyed_by_id() {
    let adapter = LangGraphAdapter::new(None);
    let graph = AgentGraph {
        nodes: vec![GraphNode {
            id: "agent-x".into(),
            agent_type: "tool".into(),
        }],
        edges: vec![],
    };
    let result = adapter.run(&graph);
    assert!(result.node_outputs.contains_key("agent-x"));
    assert!(result.node_outputs["agent-x"].contains("agent-x"));
}

// ── OlasAdapter ───────────────────────────────────────────────────────────────

#[test]
fn olas_stub_when_no_rpc_url() {
    let adapter = OlasAdapter::new(None);
    assert!(adapter.is_stub());
}

#[test]
fn olas_service_status_unknown_without_rpc() {
    let adapter = OlasAdapter::new(None);
    assert_eq!(adapter.service_status(42), OlasStatus::Unknown);
}

#[test]
fn olas_service_status_active_with_rpc() {
    let adapter = OlasAdapter::new(Some("http://localhost:8545".into()));
    assert_eq!(adapter.service_status(1), OlasStatus::Active);
}
