//! Policy decision point adapter — Tier 2.
//! Feature flags: `cedar` (Cedar policy engine), `opa` (Open Policy Agent)

use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyDecision {
    Allow,
    Deny { reason: String },
}

#[derive(Debug, Error)]
pub enum PolicyAdapterError {
    #[error("policy adapter not enabled")]
    NotEnabled,
    #[error("policy evaluation failed: {0}")]
    EvaluationFailed(String),
    #[error("policy {0} not found")]
    PolicyNotFound(String),
}

/// Evaluates authorization policies for URACE governance actions.
pub trait PolicyAdapter: Send + Sync {
    /// Evaluate a Principal-Action-Resource-Context request.
    fn evaluate(
        &self,
        principal: &str,
        action: &str,
        resource: &str,
        context: &Value,
    ) -> Result<PolicyDecision, PolicyAdapterError>;
}

/// No-op implementation — returns `NotEnabled` for all calls.
pub struct NoOpPolicyAdapter;

impl PolicyAdapter for NoOpPolicyAdapter {
    fn evaluate(
        &self,
        _principal: &str,
        _action: &str,
        _resource: &str,
        _context: &Value,
    ) -> Result<PolicyDecision, PolicyAdapterError> {
        Err(PolicyAdapterError::NotEnabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn no_op_policy_returns_not_enabled() {
        let adapter = NoOpPolicyAdapter;
        let ctx = json!({});
        assert!(matches!(
            adapter.evaluate("peer-1", "settle", "ledger", &ctx),
            Err(PolicyAdapterError::NotEnabled)
        ));
    }
}
