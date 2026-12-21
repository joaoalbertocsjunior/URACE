use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuilderTrustRoot {
    pub builders: HashMap<String, String>, // builder_id → hex-encoded Ed25519 public key
    pub quorum: usize,
}

impl BuilderTrustRoot {
    pub fn is_trusted(&self, builder_id: &str) -> Option<&str> {
        self.builders.get(builder_id).map(String::as_str)
    }
}
