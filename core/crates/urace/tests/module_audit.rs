//! Cycle 40 Sprint 273 — Module audit: static checklist of required production crates.

use urace::module_audit::{audit_modules, REQUIRED_MODULES};

#[test]
fn module_audit_lists_required_crates() {
    let modules = audit_modules();
    assert!(!modules.is_empty(), "module list must not be empty");
    assert!(modules.contains(&"urace_authority"));
    assert!(modules.contains(&"urace_ledger"));
    assert!(modules.contains(&"urace_executor"));
    assert!(modules.contains(&"urace_settlement"));
    assert!(modules.contains(&"urace_p2p"));
}

#[test]
fn module_audit_count_matches_constant() {
    let modules = audit_modules();
    assert_eq!(modules.len(), REQUIRED_MODULES.len());
}

#[test]
fn module_audit_contains_adapters() {
    let modules = audit_modules();
    assert!(modules.contains(&"urace_adapters"));
}

#[test]
fn module_audit_contains_goals_and_work() {
    let modules = audit_modules();
    assert!(modules.contains(&"urace_goals"));
    assert!(modules.contains(&"urace_work"));
    assert!(modules.contains(&"urace_benchmarking"));
}
