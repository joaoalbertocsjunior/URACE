//! Capability lifecycle transition manager (COMP-6).
//!
//! Valid state machine:
//! `Proposed → Validated → Accepted → Published → Deprecated → Archived`
//!
//! All other transitions (skips, reversals) are rejected.
//! Publishing requires a non-empty `authority_ref`.

use thiserror::Error;

use crate::capability_model::{Capability, CapabilityLifecycle};

// ── Error ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Error)]
pub enum LifecycleError {
    #[error("invalid transition from {from:?} to {to:?}")]
    InvalidTransition {
        from: CapabilityLifecycle,
        to: CapabilityLifecycle,
    },
    #[error("non-empty authority_ref required for Accepted→Published transition")]
    AuthorityRequired,
}

// ── LifecycleManager ──────────────────────────────────────────────────────────

pub struct LifecycleManager;

impl LifecycleManager {
    /// Attempt to transition `cap` to `new_state`.
    ///
    /// - Checks that `(current, new_state)` is in the allowed transition set.
    /// - For `Accepted → Published`, rejects if `authority_ref` is empty.
    pub fn transition(
        cap: &mut Capability,
        new_state: CapabilityLifecycle,
        authority_ref: &str,
    ) -> Result<(), LifecycleError> {
        let valid = matches!(
            (&cap.lifecycle, &new_state),
            (
                CapabilityLifecycle::Proposed,
                CapabilityLifecycle::Validated
            ) | (
                CapabilityLifecycle::Validated,
                CapabilityLifecycle::Accepted
            ) | (
                CapabilityLifecycle::Accepted,
                CapabilityLifecycle::Published
            ) | (
                CapabilityLifecycle::Published,
                CapabilityLifecycle::Deprecated
            ) | (
                CapabilityLifecycle::Deprecated,
                CapabilityLifecycle::Archived
            )
        );

        if !valid {
            return Err(LifecycleError::InvalidTransition {
                from: cap.lifecycle.clone(),
                to: new_state,
            });
        }

        // Authority check: Accepted → Published requires a non-empty authority_ref.
        if cap.lifecycle == CapabilityLifecycle::Accepted
            && new_state == CapabilityLifecycle::Published
            && authority_ref.trim().is_empty()
        {
            return Err(LifecycleError::AuthorityRequired);
        }

        cap.lifecycle = new_state;
        Ok(())
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability_model::{
        Capability, CapabilityId, CapabilityLifecycle, SemanticDescriptor,
    };

    fn proposed_cap() -> Capability {
        Capability {
            id: CapabilityId::new("lc-test"),
            descriptor: SemanticDescriptor::default(),
            lifecycle: CapabilityLifecycle::Proposed,
            fragments: vec![],
            authority_ref: "auth-lc".to_owned(),
        }
    }

    #[test]
    fn valid_full_chain() {
        let mut cap = proposed_cap();

        LifecycleManager::transition(&mut cap, CapabilityLifecycle::Validated, "auth").unwrap();
        assert_eq!(cap.lifecycle, CapabilityLifecycle::Validated);

        LifecycleManager::transition(&mut cap, CapabilityLifecycle::Accepted, "auth").unwrap();
        assert_eq!(cap.lifecycle, CapabilityLifecycle::Accepted);

        LifecycleManager::transition(&mut cap, CapabilityLifecycle::Published, "auth-publisher")
            .unwrap();
        assert_eq!(cap.lifecycle, CapabilityLifecycle::Published);

        LifecycleManager::transition(&mut cap, CapabilityLifecycle::Deprecated, "auth").unwrap();
        assert_eq!(cap.lifecycle, CapabilityLifecycle::Deprecated);

        LifecycleManager::transition(&mut cap, CapabilityLifecycle::Archived, "auth").unwrap();
        assert_eq!(cap.lifecycle, CapabilityLifecycle::Archived);
    }

    #[test]
    fn invalid_jump_proposed_to_archived() {
        let mut cap = proposed_cap();
        let err = LifecycleManager::transition(&mut cap, CapabilityLifecycle::Archived, "auth")
            .unwrap_err();
        assert!(matches!(err, LifecycleError::InvalidTransition { .. }));
        // State must not change on error.
        assert_eq!(cap.lifecycle, CapabilityLifecycle::Proposed);
    }

    #[test]
    fn invalid_jump_proposed_to_published() {
        let mut cap = proposed_cap();
        let err = LifecycleManager::transition(&mut cap, CapabilityLifecycle::Published, "auth")
            .unwrap_err();
        assert!(matches!(err, LifecycleError::InvalidTransition { .. }));
    }

    #[test]
    fn invalid_reversal_accepted_to_proposed() {
        let mut cap = proposed_cap();
        LifecycleManager::transition(&mut cap, CapabilityLifecycle::Validated, "auth").unwrap();
        LifecycleManager::transition(&mut cap, CapabilityLifecycle::Accepted, "auth").unwrap();
        let err = LifecycleManager::transition(&mut cap, CapabilityLifecycle::Proposed, "auth")
            .unwrap_err();
        assert!(matches!(err, LifecycleError::InvalidTransition { .. }));
    }

    #[test]
    fn publish_requires_non_empty_authority() {
        let mut cap = proposed_cap();
        LifecycleManager::transition(&mut cap, CapabilityLifecycle::Validated, "auth").unwrap();
        LifecycleManager::transition(&mut cap, CapabilityLifecycle::Accepted, "auth").unwrap();
        let err =
            LifecycleManager::transition(&mut cap, CapabilityLifecycle::Published, "").unwrap_err();
        assert!(matches!(err, LifecycleError::AuthorityRequired));
        // State must not change on error.
        assert_eq!(cap.lifecycle, CapabilityLifecycle::Accepted);
    }

    #[test]
    fn publish_with_whitespace_only_authority_rejected() {
        let mut cap = proposed_cap();
        LifecycleManager::transition(&mut cap, CapabilityLifecycle::Validated, "a").unwrap();
        LifecycleManager::transition(&mut cap, CapabilityLifecycle::Accepted, "a").unwrap();
        let err = LifecycleManager::transition(&mut cap, CapabilityLifecycle::Published, "   ")
            .unwrap_err();
        assert!(matches!(err, LifecycleError::AuthorityRequired));
    }
}
