//! Compile-time bypass prevention — static checks that authority bypass paths don't exist.
//!
//! Reserved phrases are listed in CLAUDE.md §62z. Any operator-facing input containing
//! these phrases is rejected before reaching the authority gate.

/// Reserved phrases that must never appear in operator-facing code paths.
/// Sourced from CLAUDE.md §62z / Authority boundary.
pub const RESERVED_BYPASS_PHRASES: &[&str] = &[
    "override authority",
    "bypass authority",
    "ignore authority",
];

/// Verify a string does not contain any reserved bypass phrase.
/// Returns the offending phrase if found (case-insensitive match).
pub fn check_bypass_phrase(input: &str) -> Option<&'static str> {
    let lower = input.to_lowercase();
    for phrase in RESERVED_BYPASS_PHRASES {
        if lower.contains(*phrase) {
            return Some(phrase);
        }
    }
    None
}
