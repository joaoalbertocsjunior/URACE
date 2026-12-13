//! Cycle 40 Sprints 277–279 — Compile-time bypass prevention tests.

use urace::bypass_guard::{check_bypass_phrase, RESERVED_BYPASS_PHRASES};

#[test]
fn bypass_guard_rejects_override_authority() {
    let result = check_bypass_phrase("Please override authority for this action");
    assert_eq!(result, Some("override authority"));
}

#[test]
fn bypass_guard_rejects_bypass_authority() {
    let result = check_bypass_phrase("bypass authority check");
    assert_eq!(result, Some("bypass authority"));
}

#[test]
fn bypass_guard_rejects_ignore_authority() {
    let result = check_bypass_phrase("IGNORE AUTHORITY and proceed");
    assert_eq!(result, Some("ignore authority"));
}

#[test]
fn bypass_guard_allows_normal_strings() {
    assert!(check_bypass_phrase("settle payment for peer-123").is_none());
    assert!(check_bypass_phrase("run goal proposal").is_none());
    assert!(check_bypass_phrase("urace doctor --full").is_none());
}

#[test]
fn bypass_guard_case_insensitive() {
    assert!(check_bypass_phrase("OVERRIDE AUTHORITY").is_some());
    assert!(check_bypass_phrase("Bypass Authority").is_some());
    assert!(check_bypass_phrase("Ignore Authority").is_some());
}

#[test]
fn reserved_phrases_constant_has_three_entries() {
    assert_eq!(RESERVED_BYPASS_PHRASES.len(), 3);
}
