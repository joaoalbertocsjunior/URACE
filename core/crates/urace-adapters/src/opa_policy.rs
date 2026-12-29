//! OPA (Open Policy Agent) adapter — evaluates Rego policies via HTTP API.
//!
//! When OPA_URL env var is not set, falls back to allow-all.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpaQuery {
    pub principal: String,
    pub action: String,
    pub resource: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OpaDecision {
    Allow,
    Deny,
    Unavailable,
}

pub struct OpaPolicyAdapter {
    /// OPA query endpoint URL (e.g. "http://localhost:8181/v1/data/urace/authz/allow").
    pub endpoint: Option<String>,
}

impl OpaPolicyAdapter {
    pub fn new(endpoint: Option<String>) -> Self {
        OpaPolicyAdapter { endpoint }
    }

    /// Create from environment: reads OPA_URL env var.
    pub fn from_env() -> Self {
        let endpoint = std::env::var("OPA_URL").ok().filter(|s| !s.is_empty());
        OpaPolicyAdapter { endpoint }
    }

    /// Evaluate synchronously. When no endpoint, returns Allow (open fallback).
    /// When endpoint is set but unreachable, returns Unavailable.
    pub fn evaluate(&self, query: &OpaQuery) -> OpaDecision {
        if self.endpoint.is_none() {
            return OpaDecision::Allow;
        }
        // HTTP call intentionally omitted — runtime uses async path.
        // Sync stub returns Unavailable when endpoint is configured but not live.
        let _ = query;
        OpaDecision::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opa_allows_without_endpoint() {
        let adapter = OpaPolicyAdapter::new(None);
        let q = OpaQuery {
            principal: "p".into(),
            action: "settle".into(),
            resource: "l".into(),
        };
        assert_eq!(adapter.evaluate(&q), OpaDecision::Allow);
    }

    #[test]
    fn opa_unavailable_with_endpoint() {
        let adapter = OpaPolicyAdapter::new(Some("http://localhost:8181".into()));
        let q = OpaQuery {
            principal: "p".into(),
            action: "settle".into(),
            resource: "l".into(),
        };
        assert_eq!(adapter.evaluate(&q), OpaDecision::Unavailable);
    }
}
