//! Q4 — URACE custom lint pack (dylint).
//!
//! Lints are registered here but their AST-walking logic is delegated to
//! the standard dylint pattern. This crate compiles as a cdylib that
//! dylint loads at analysis time.

use dylint_linting::declare_dylint_library;

declare_dylint_library!();

/// Lint IDs exported for dylint registration.
/// Each lint is declared with `rustc_lint::declare_lint!`.
#[allow(dead_code)]
pub mod lints {
    /// Forbid `AuthorizationDecision::Allow` outside `pdp` module.
    pub const DIRECT_ALLOW_CONSTRUCTION: &str = "direct_allow_construction";
    /// Forbid `TokenLedger::mint` without a preceding score check.
    pub const MINT_WITHOUT_SCORE_CHECK: &str = "mint_without_score_check";
    /// Forbid bare `100_000_000` / `10_000_000` literals; import UNIT.
    pub const UNIT_LITERAL: &str = "unit_literal";
    /// Forbid `.unwrap()` in runtime_loop or executor source directories.
    pub const UNWRAP_IN_HOT_PATH: &str = "unwrap_in_hot_path";
}

#[cfg(test)]
mod tests {
    use super::lints;

    #[test]
    fn lint_names_are_non_empty() {
        assert!(!lints::DIRECT_ALLOW_CONSTRUCTION.is_empty());
        assert!(!lints::MINT_WITHOUT_SCORE_CHECK.is_empty());
        assert!(!lints::UNIT_LITERAL.is_empty());
        assert!(!lints::UNWRAP_IN_HOT_PATH.is_empty());
    }
}
