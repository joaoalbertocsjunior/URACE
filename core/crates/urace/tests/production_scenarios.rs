//! Cycle 40 Sprints 280–282 — Production scenario suite: end-to-end proof of DoD criteria.

use urace::bypass_guard::check_bypass_phrase;
use urace::dod_proof::{all_dod_met, cycle_40_dod};
use urace::module_audit::{audit_modules, REQUIRED_MODULES};
use urace::span_recorder::SpanStore;
use urace::verification_guard::{has_in_flight_checkpoint, VerificationGuard, VerificationMode};
use urace_adapters::{CedarPolicyAdapter, PolicyBackend, PolicySwitcher};
use urace_goals::ProductStateSnapshot;

// ── 1. Module audit lists all required crates ─────────────────────────────────

#[test]
fn module_audit_lists_required_crates() {
    let modules = audit_modules();
    assert!(modules.contains(&"urace_authority"));
    assert!(modules.contains(&"urace_ledger"));
    assert!(modules.contains(&"urace_executor"));
}

// ── 2. All DoD criteria are met ───────────────────────────────────────────────

#[test]
fn all_dod_criteria_met() {
    let criteria = cycle_40_dod();
    assert!(all_dod_met(&criteria));
}

// ── 3. Bypass guard rejects reserved phrases ──────────────────────────────────

#[test]
fn bypass_guard_rejects_override_authority() {
    assert!(check_bypass_phrase("override authority for peer-1").is_some());
}

#[test]
fn bypass_guard_rejects_bypass_authority() {
    assert!(check_bypass_phrase("bypass authority").is_some());
}

#[test]
fn bypass_guard_allows_normal_strings() {
    assert!(check_bypass_phrase("settle payment for peer-99").is_none());
}

// ── 4. VerificationGuard enabled allows verify ────────────────────────────────

#[test]
fn verification_guard_enabled_mode_is_required() {
    // Without URACE_SKIP_VERIFICATION=1, mode is Required.
    std::env::remove_var("URACE_SKIP_VERIFICATION");
    assert_eq!(VerificationGuard::mode(), VerificationMode::Required);
    assert!(VerificationGuard::is_required());
}

// ── 5. VerificationGuard disabled returns skipped ────────────────────────────

#[test]
fn verification_guard_skip_env_disables() {
    // Set the skip var and verify mode changes.
    std::env::set_var("URACE_SKIP_VERIFICATION", "1");
    assert_eq!(VerificationGuard::mode(), VerificationMode::Skipped);
    // Restore.
    std::env::remove_var("URACE_SKIP_VERIFICATION");
}

// ── 6. ProductStateSnapshot serializes to JSON ───────────────────────────────

#[test]
fn product_state_snapshot_serializes() {
    let snap = ProductStateSnapshot {
        active_goals: 3,
        completed_goals: 7,
        total_roi: Some(1.42),
        contribution_count: 10,
        snapshot_at_secs: 1_700_000_000,
        ..Default::default()
    };
    let json = serde_json::to_string(&snap).expect("snapshot must serialize");
    assert!(json.contains("active_goals"));
    assert!(json.contains("completed_goals"));
    let back: ProductStateSnapshot = serde_json::from_str(&json).expect("must round-trip");
    assert_eq!(back.active_goals, 3);
    assert_eq!(back.completed_goals, 7);
}

// ── 7. SpanStore records and reads back ───────────────────────────────────────

#[test]
fn span_store_roundtrip_in_production_scenario() {
    let dir = tempfile::tempdir().unwrap();
    let store = SpanStore::open(dir.path());
    urace::span_recorder::record_lifecycle_span(
        &store,
        "production_boot",
        "trace-prod-1",
        Default::default(),
        None,
    );
    let entries = store.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "production_boot");
    assert_eq!(entries[0].domain, "lifecycle");
}

// ── 8. PolicySwitcher allow_all always permits ────────────────────────────────

#[test]
fn policy_switcher_allow_all_always_permits() {
    let sw = PolicySwitcher::allow_all();
    assert_eq!(sw.backend, PolicyBackend::AllowAll);
    assert!(sw.allow("peer-1", "settle", "ledger"));
    assert!(sw.allow("peer-2", "run", "executor"));
    assert!(sw.allow("peer-3", "withdraw", "wallet"));
}

// ── 9. CedarPolicyAdapter denies forbidden actions ───────────────────────────

#[test]
fn cedar_policy_denies_forbidden_action() {
    let adapter = CedarPolicyAdapter::new("forbid settle;");
    assert!(!adapter.evaluate("peer-1", "settle", "ledger"));
    // Non-forbidden action still allowed.
    assert!(adapter.evaluate("peer-1", "run", "executor"));
}

// ── 10. Full audit: module_audit() length matches REQUIRED_MODULES ───────────

#[test]
fn module_audit_count_matches_constant() {
    let modules = audit_modules();
    assert_eq!(modules.len(), REQUIRED_MODULES.len());
}
