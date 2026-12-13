//! Integration tests for the Cedar/OPA policy adapter layer (Cycle 33).

use urace_adapters::{
    CedarPolicyAdapter,
    OpaDecision, OpaPolicyAdapter, OpaQuery,
    PolicyBackend, PolicySwitcher,
};

// ── CedarPolicyAdapter ────────────────────────────────────────────────────────

#[test]
fn cedar_allows_by_default_empty_policy() {
    let adapter = CedarPolicyAdapter::new("");
    assert!(adapter.evaluate("peer-1", "settle", "ledger"));
}

#[test]
fn cedar_denies_explicit_forbid_action() {
    let adapter = CedarPolicyAdapter::new("forbid settle;");
    assert!(!adapter.evaluate("peer-1", "settle", "ledger"));
}

#[test]
fn cedar_wildcard_forbid_denies_all_actions() {
    let adapter = CedarPolicyAdapter::new("forbid *;");
    assert!(!adapter.evaluate("peer-1", "run", "executor"));
    assert!(!adapter.evaluate("peer-2", "settle", "ledger"));
}

#[test]
fn cedar_forbid_does_not_affect_other_actions() {
    let adapter = CedarPolicyAdapter::new("forbid settle;");
    assert!(adapter.evaluate("peer-1", "run", "executor"));
}

// ── OpaPolicyAdapter ──────────────────────────────────────────────────────────

#[test]
fn opa_returns_allow_without_endpoint() {
    let adapter = OpaPolicyAdapter::new(None);
    let q = OpaQuery {
        principal: "peer-1".into(),
        action: "settle".into(),
        resource: "ledger".into(),
    };
    assert_eq!(adapter.evaluate(&q), OpaDecision::Allow);
}

#[test]
fn opa_returns_unavailable_with_unreachable_endpoint() {
    let adapter = OpaPolicyAdapter::new(Some("http://127.0.0.1:19999".into()));
    let q = OpaQuery {
        principal: "peer-1".into(),
        action: "settle".into(),
        resource: "ledger".into(),
    };
    assert_eq!(adapter.evaluate(&q), OpaDecision::Unavailable);
}

#[test]
fn opa_from_env_returns_none_endpoint_when_unset() {
    // Ensure OPA_URL is not set for this test.
    std::env::remove_var("OPA_URL");
    let adapter = OpaPolicyAdapter::from_env();
    assert!(adapter.endpoint.is_none());
}

// ── PolicySwitcher ────────────────────────────────────────────────────────────

#[test]
fn switcher_allow_all_permits_any_triple() {
    let sw = PolicySwitcher::allow_all();
    assert_eq!(sw.backend, PolicyBackend::AllowAll);
    assert!(sw.allow("peer-x", "settle", "ledger"));
    assert!(sw.allow("peer-y", "withdraw", "wallet"));
}

#[test]
fn switcher_cedar_denies_forbidden_action() {
    let sw = PolicySwitcher::with_cedar("forbid withdraw;");
    assert!(!sw.allow("peer-1", "withdraw", "wallet"));
}

#[test]
fn switcher_cedar_allows_non_forbidden_action() {
    let sw = PolicySwitcher::with_cedar("forbid withdraw;");
    assert!(sw.allow("peer-1", "run", "executor"));
}

#[test]
fn switcher_opa_open_fallback_when_unavailable() {
    // Endpoint set but unreachable → Unavailable → open fallback → allow.
    let sw = PolicySwitcher::with_opa(Some("http://127.0.0.1:19998".into()));
    assert!(sw.allow("peer-1", "settle", "ledger"));
}
