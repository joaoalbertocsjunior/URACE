//! SourceBoundary — bypassless scope enforcement for URACE internal feeds.
//!
//! Prevents any source adapter or external caller from accessing protected
//! internal scopes via prefix-matching. The boundary is enforced before
//! every feed fetch and before any action dispatched through the runtime.
//!
//! # Protected scopes
//! - `authority.*`     — §62z authority gate internals
//! - `ledger.mint.*`   — mint operations
//! - `identity.keys.*` — private key material
//! - `kademlia.routing.*` — DHT routing table mutations
//!
//! All other action prefixes are allowed by default.

/// A scope classification returned by `SourceBoundary::check`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtectedScope {
    /// The action is permitted.
    Allowed,
    /// The action is blocked — cannot be overridden without governance approval.
    Blocked,
}

/// Protected action-prefix rules.
///
/// An action is blocked if it starts with any entry in this list.
/// Matching is case-insensitive and uses prefix semantics.
static BLOCKED_PREFIXES: &[&str] = &[
    "authority.",
    "ledger.mint.",
    "identity.keys.",
    "kademlia.routing.",
];

pub struct SourceBoundary;

impl SourceBoundary {
    /// Check whether `action` is permitted.
    ///
    /// Returns `ProtectedScope::Blocked` if the action matches a blocked prefix,
    /// `ProtectedScope::Allowed` otherwise.
    ///
    /// This method is intentionally synchronous and infallible — there is no
    /// exception path, no "try" semantics, and no override parameter.
    pub fn check(action: &str) -> ProtectedScope {
        let lower = action.to_lowercase();
        for prefix in BLOCKED_PREFIXES {
            if lower.starts_with(prefix) {
                return ProtectedScope::Blocked;
            }
        }
        ProtectedScope::Allowed
    }

    /// All blocked prefixes (for audit/introspection purposes).
    pub fn blocked_prefixes() -> &'static [&'static str] {
        BLOCKED_PREFIXES
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_actions_pass() {
        assert_eq!(
            SourceBoundary::check("urace.feed.goals"),
            ProtectedScope::Allowed
        );
        assert_eq!(
            SourceBoundary::check("urace.feed.reputation"),
            ProtectedScope::Allowed
        );
        assert_eq!(
            SourceBoundary::check("urace.feed.epochs"),
            ProtectedScope::Allowed
        );
        assert_eq!(
            SourceBoundary::check("metrics.read"),
            ProtectedScope::Allowed
        );
    }

    #[test]
    fn authority_prefix_is_blocked() {
        assert_eq!(
            SourceBoundary::check("authority.resolve"),
            ProtectedScope::Blocked
        );
        assert_eq!(
            SourceBoundary::check("authority.override"),
            ProtectedScope::Blocked
        );
    }

    #[test]
    fn ledger_mint_is_blocked() {
        assert_eq!(
            SourceBoundary::check("ledger.mint.emit"),
            ProtectedScope::Blocked
        );
        assert_eq!(
            SourceBoundary::check("ledger.mint.qualified_acceptance"),
            ProtectedScope::Blocked
        );
    }

    #[test]
    fn identity_keys_is_blocked() {
        assert_eq!(
            SourceBoundary::check("identity.keys.sign"),
            ProtectedScope::Blocked
        );
        assert_eq!(
            SourceBoundary::check("identity.keys.export"),
            ProtectedScope::Blocked
        );
    }

    #[test]
    fn kademlia_routing_is_blocked() {
        assert_eq!(
            SourceBoundary::check("kademlia.routing.add"),
            ProtectedScope::Blocked
        );
        assert_eq!(
            SourceBoundary::check("kademlia.routing.remove"),
            ProtectedScope::Blocked
        );
    }

    #[test]
    fn case_insensitive_match() {
        assert_eq!(
            SourceBoundary::check("AUTHORITY.resolve"),
            ProtectedScope::Blocked
        );
        assert_eq!(
            SourceBoundary::check("LEDGER.MINT.emit"),
            ProtectedScope::Blocked
        );
    }

    #[test]
    fn partial_prefix_does_not_match() {
        // "authority" without trailing dot is NOT a blocked action.
        assert_eq!(SourceBoundary::check("authority"), ProtectedScope::Allowed);
        // "ledger.minting" does not start with "ledger.mint." exactly.
        assert_eq!(
            SourceBoundary::check("ledger.minting.stats"),
            ProtectedScope::Allowed
        );
    }

    #[test]
    fn blocked_prefixes_list_is_non_empty() {
        assert!(!SourceBoundary::blocked_prefixes().is_empty());
    }
}
