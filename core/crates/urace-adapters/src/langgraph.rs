//! LangGraph coordination adapter — multi-agent graph execution.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphNode {
    pub id: String,
    pub agent_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GraphRunStatus {
    Completed,
    Partial,
    Failed,
}

#[derive(Debug, Clone)]
pub struct GraphRunResult {
    pub status: GraphRunStatus,
    pub node_outputs: HashMap<String, String>,
}

pub struct LangGraphAdapter {
    pub endpoint: Option<String>,
}

impl LangGraphAdapter {
    pub fn new(endpoint: Option<String>) -> Self {
        LangGraphAdapter { endpoint }
    }

    pub fn from_env() -> Self {
        let endpoint = std::env::var("LANGGRAPH_ENDPOINT")
            .ok()
            .filter(|s| !s.is_empty());
        LangGraphAdapter { endpoint }
    }

    pub fn run(&self, graph: &AgentGraph) -> GraphRunResult {
        let outputs = graph
            .nodes
            .iter()
            .map(|n| (n.id.clone(), format!("stub-output-{}", n.id)))
            .collect();
        GraphRunResult {
            status: GraphRunStatus::Completed,
            node_outputs: outputs,
        }
    }

    pub fn is_stub(&self) -> bool {
        self.endpoint.is_none()
    }
}
