//! Runtime policy switcher — selects Cedar or OPA adapter at runtime.

use crate::cedar_policy::CedarPolicyAdapter;
use crate::opa_policy::{OpaDecision, OpaPolicyAdapter, OpaQuery};

#[derive(Debug, Clone, PartialEq)]
pub enum PolicyBackend {
    Cedar,
    Opa,
    AllowAll,
}

pub struct PolicySwitcher {
    pub backend: PolicyBackend,
    pub cedar: Option<CedarPolicyAdapter>,
    pub opa: Option<OpaPolicyAdapter>,
}

impl PolicySwitcher {
    pub fn allow_all() -> Self {
        PolicySwitcher {
            backend: PolicyBackend::AllowAll,
            cedar: None,
            opa: None,
        }
    }

    pub fn with_cedar(policy_set: impl Into<String>) -> Self {
        PolicySwitcher {
            backend: PolicyBackend::Cedar,
            cedar: Some(CedarPolicyAdapter::new(policy_set)),
            opa: None,
        }
    }

    pub fn with_opa(endpoint: Option<String>) -> Self {
        PolicySwitcher {
            backend: PolicyBackend::Opa,
            cedar: None,
            opa: Some(OpaPolicyAdapter::new(endpoint)),
        }
    }

    /// Evaluate. AllowAll → true. Cedar → CedarPolicyAdapter::evaluate. OPA unavailable → true (open fallback).
    pub fn allow(&self, principal: &str, action: &str, resource: &str) -> bool {
        match self.backend {
            PolicyBackend::AllowAll => true,
            PolicyBackend::Cedar => self
                .cedar
                .as_ref()
                .map_or(true, |c| c.evaluate(principal, action, resource)),
            PolicyBackend::Opa => {
                let q = OpaQuery {
                    principal: principal.to_owned(),
                    action: action.to_owned(),
                    resource: resource.to_owned(),
                };
                match self
                    .opa
                    .as_ref()
                    .map_or(OpaDecision::Allow, |o| o.evaluate(&q))
                {
                    OpaDecision::Allow => true,
                    OpaDecision::Deny => false,
                    OpaDecision::Unavailable => true, // open fallback
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_all_permits_everything() {
        let sw = PolicySwitcher::allow_all();
        assert!(sw.allow("peer-1", "settle", "ledger"));
        assert!(sw.allow("peer-2", "run", "executor"));
    }

    #[test]
    fn cedar_switcher_denies_forbidden_action() {
        let sw = PolicySwitcher::with_cedar("forbid settle;");
        assert!(!sw.allow("peer-1", "settle", "ledger"));
    }

    #[test]
    fn cedar_switcher_allows_non_forbidden() {
        let sw = PolicySwitcher::with_cedar("forbid settle;");
        assert!(sw.allow("peer-1", "run", "executor"));
    }

    #[test]
    fn opa_switcher_allows_when_unavailable() {
        let sw = PolicySwitcher::with_opa(Some("http://localhost:9999".into()));
        // Unavailable → open fallback → allow
        assert!(sw.allow("peer-1", "settle", "ledger"));
    }

    #[test]
    fn opa_switcher_allows_without_endpoint() {
        let sw = PolicySwitcher::with_opa(None);
        assert!(sw.allow("peer-1", "run", "executor"));
    }
}
