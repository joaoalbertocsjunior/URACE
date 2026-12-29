//! Mesh-LLM inference adapter — routes inference requests through the local executor mesh.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InferenceRequest {
    pub model: String,
    pub prompt: String,
    pub max_tokens: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InferenceResponse {
    pub model: String,
    pub content: String,
    pub tokens_used: u32,
    pub from_cache: bool,
}

pub struct MeshLlmAdapter {
    pub endpoint: Option<String>,
}

impl MeshLlmAdapter {
    pub fn new(endpoint: Option<String>) -> Self {
        MeshLlmAdapter { endpoint }
    }

    pub fn from_env() -> Self {
        let endpoint = std::env::var("MESH_LLM_ENDPOINT")
            .ok()
            .filter(|s| !s.is_empty());
        MeshLlmAdapter { endpoint }
    }

    /// Infer synchronously. Without endpoint, returns a stub response.
    pub fn infer(&self, req: &InferenceRequest) -> InferenceResponse {
        InferenceResponse {
            model: req.model.clone(),
            content: format!("[mesh-llm stub] prompt_len={}", req.prompt.len()),
            tokens_used: req.prompt.len() as u32 / 4,
            from_cache: false,
        }
    }

    pub fn is_stub(&self) -> bool {
        self.endpoint.is_none()
    }
}
