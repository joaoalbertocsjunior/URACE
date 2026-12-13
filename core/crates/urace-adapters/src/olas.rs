//! Olas (Autonolas) coordination adapter — on-chain multi-agent service registry.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OlasService {
    pub service_id: u64,
    pub name: String,
    pub agent_instances: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OlasStatus {
    Active,
    Inactive,
    Unknown,
}

pub struct OlasAdapter {
    pub rpc_url: Option<String>,
}

impl OlasAdapter {
    pub fn new(rpc_url: Option<String>) -> Self {
        OlasAdapter { rpc_url }
    }

    pub fn from_env() -> Self {
        let rpc_url = std::env::var("OLAS_RPC_URL").ok().filter(|s| !s.is_empty());
        OlasAdapter { rpc_url }
    }

    pub fn service_status(&self, _service_id: u64) -> OlasStatus {
        if self.rpc_url.is_none() {
            OlasStatus::Unknown
        } else {
            OlasStatus::Active
        }
    }

    pub fn is_stub(&self) -> bool {
        self.rpc_url.is_none()
    }
}
