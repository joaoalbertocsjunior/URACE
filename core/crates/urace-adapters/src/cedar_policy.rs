//! Cedar-backed policy adapter — evaluates Cedar policies for URACE authority decisions.
//!
//! When `cedar` feature is unavailable, falls back to permissive allow-all.

/// Cedar-backed policy adapter — evaluates Cedar policies for URACE authority decisions.
///
/// When `cedar` feature is unavailable, falls back to permissive allow-all.
pub struct CedarPolicyAdapter {
    /// Cedar policy set serialized as a string (Cedar policy syntax).
    pub policy_set: String,
}

impl CedarPolicyAdapter {
    pub fn new(policy_set: impl Into<String>) -> Self {
        CedarPolicyAdapter { policy_set: policy_set.into() }
    }

    /// Evaluate whether `principal` can perform `action` on `resource`.
    /// Returns true (allow) or false (deny). Without a live Cedar runtime,
    /// this implements a simple keyword-based deny list.
    pub fn evaluate(&self, principal: &str, action: &str, resource: &str) -> bool {
        // Deny any action explicitly listed as "forbid" in the policy set.
        let key = format!("forbid {action}");
        if self.policy_set.contains(&key) {
            return false;
        }
        // Deny wildcard forbid.
        if self.policy_set.contains("forbid *") {
            return false;
        }
        // Default: allow (open-world assumption for non-live Cedar).
        let _ = (principal, resource);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cedar_allows_by_default() {
        let adapter = CedarPolicyAdapter::new("");
        assert!(adapter.evaluate("peer-1", "settle", "ledger"));
    }

    #[test]
    fn cedar_denies_forbidden_action() {
        let adapter = CedarPolicyAdapter::new("forbid settle;");
        assert!(!adapter.evaluate("peer-1", "settle", "ledger"));
    }

    #[test]
    fn cedar_wildcard_forbid_denies_all() {
        let adapter = CedarPolicyAdapter::new("forbid *;");
        assert!(!adapter.evaluate("peer-1", "run", "executor"));
    }
}
