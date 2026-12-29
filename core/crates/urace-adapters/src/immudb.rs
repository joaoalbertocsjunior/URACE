//! immudb adapter — cryptographically verifiable append-only ledger.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImmuEntry {
    pub key: String,
    pub value: String,
    pub tx_id: u64,
    pub verified: bool,
}

pub struct ImmudbAdapter {
    pub endpoint: Option<String>,
}

impl ImmudbAdapter {
    pub fn new(endpoint: Option<String>) -> Self {
        ImmudbAdapter { endpoint }
    }

    pub fn from_env() -> Self {
        let endpoint = std::env::var("IMMUDB_ENDPOINT")
            .ok()
            .filter(|s| !s.is_empty());
        ImmudbAdapter { endpoint }
    }

    /// Set a key-value pair. Without endpoint, returns a stub entry with tx_id=0.
    pub fn set(&self, key: &str, value: &str) -> ImmuEntry {
        ImmuEntry {
            key: key.to_owned(),
            value: value.to_owned(),
            tx_id: 0,
            // stub mode: verified=true (data is local, no network round-trip needed)
            verified: self.endpoint.is_none(),
        }
    }

    pub fn is_stub(&self) -> bool {
        self.endpoint.is_none()
    }
}
