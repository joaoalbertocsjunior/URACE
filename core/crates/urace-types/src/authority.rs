//! Authority resolution outcome types — §62z invariant.
//!
//! Outcomes mirror `authority.py`. UNRESOLVED must always be treated as DENIED.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AuthorityOutcome {
    AutonomouslyAuthorized,
    Denied,
    RequiresAuthoritativeDecision,
    /// Unresolved must be treated as Denied — never proceed on Unresolved.
    Unresolved,
}

impl AuthorityOutcome {
    pub fn is_allowed(&self) -> bool {
        matches!(self, AuthorityOutcome::AutonomouslyAuthorized)
    }

    /// Returns true if execution may proceed (only AUTONOMOUSLY_AUTHORIZED).
    pub fn may_proceed(&self) -> bool {
        self.is_allowed()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthorityResolution {
    pub outcome: AuthorityOutcome,
    pub basis: String,
    pub gate: String,
    pub resolved_at: String,
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unresolved_must_not_proceed() {
        // §62z invariant: UNRESOLVED is treated as DENIED — never proceed.
        assert!(!AuthorityOutcome::Unresolved.may_proceed());
        assert!(!AuthorityOutcome::Unresolved.is_allowed());
    }

    #[test]
    fn denied_must_not_proceed() {
        assert!(!AuthorityOutcome::Denied.may_proceed());
    }

    #[test]
    fn requires_authoritative_decision_must_not_proceed() {
        assert!(!AuthorityOutcome::RequiresAuthoritativeDecision.may_proceed());
    }

    #[test]
    fn autonomously_authorized_may_proceed() {
        assert!(AuthorityOutcome::AutonomouslyAuthorized.may_proceed());
        assert!(AuthorityOutcome::AutonomouslyAuthorized.is_allowed());
    }

    #[test]
    fn authority_outcome_serialises_as_screaming_snake_case() {
        let json = serde_json::to_string(&AuthorityOutcome::AutonomouslyAuthorized).unwrap();
        assert!(json.contains("AUTONOMOUSLY_AUTHORIZED"), "got: {json}");

        let json_denied = serde_json::to_string(&AuthorityOutcome::Denied).unwrap();
        assert!(json_denied.contains("DENIED"), "got: {json_denied}");

        let json_unresolved = serde_json::to_string(&AuthorityOutcome::Unresolved).unwrap();
        assert!(
            json_unresolved.contains("UNRESOLVED"),
            "got: {json_unresolved}"
        );
    }

    #[test]
    fn authority_outcome_roundtrips_via_json() {
        for outcome in [
            AuthorityOutcome::AutonomouslyAuthorized,
            AuthorityOutcome::Denied,
            AuthorityOutcome::RequiresAuthoritativeDecision,
            AuthorityOutcome::Unresolved,
        ] {
            let json = serde_json::to_string(&outcome).unwrap();
            let back: AuthorityOutcome = serde_json::from_str(&json).unwrap();
            assert_eq!(outcome, back);
        }
    }
}
