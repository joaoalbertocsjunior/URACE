//! OpenBao (Vault fork) secrets adapter — retrieves secrets for URACE operators.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecretData {
    pub data: HashMap<String, String>,
}

pub struct OpenBaoAdapter {
    pub endpoint: Option<String>,
    pub token: Option<String>,
}

impl OpenBaoAdapter {
    pub fn new(endpoint: Option<String>, token: Option<String>) -> Self {
        OpenBaoAdapter { endpoint, token }
    }

    pub fn from_env() -> Self {
        let endpoint = std::env::var("OPENBAO_ADDR").ok().filter(|s| !s.is_empty());
        let token = std::env::var("OPENBAO_TOKEN")
            .ok()
            .filter(|s| !s.is_empty());
        OpenBaoAdapter { endpoint, token }
    }

    /// Read a secret at path. Without endpoint returns None (stub).
    pub fn read_secret(&self, _path: &str) -> Option<SecretData> {
        if self.endpoint.is_none() {
            None
        } else {
            Some(SecretData {
                data: HashMap::new(),
            })
        }
    }

    pub fn is_configured(&self) -> bool {
        self.endpoint.is_some() && self.token.is_some()
    }
}
