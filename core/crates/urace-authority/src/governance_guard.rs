use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Paths that autonomous executors may NEVER modify without a signed human override.
static PROTECTED_GOVERNANCE_PATHS: &[&str] = &[
    "intent",
    "authority",
    "acceptance_thresholds",
    "budget_caps",
    "kernel_invariants",
    "quality_floor",
    "reconciliation_rules",
];

pub struct GovernanceGuard;

#[derive(Debug, Error)]
pub enum GovernanceGuardError {
    #[error("path '{path}' is a protected governance path; human override token required")]
    ProtectedPath { path: String },
    #[error("override token signature invalid")]
    InvalidOverrideToken,
    #[error("override token expired")]
    OverrideTokenExpired,
}

/// A human-signed override token permitting autonomous modification of a
/// single protected governance path within a validity window.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HumanOverrideToken {
    pub token_id: String,
    pub path: String,
    pub issued_at_secs: u64,
    pub expires_at_secs: u64,
    /// Ed25519 signature by operator key over (token_id || path || issued_at || expires_at).
    pub signature_hex: String,
}

impl GovernanceGuard {
    /// Returns true if the path prefix matches any protected governance path.
    /// e.g. `"authority/policy"` matches `"authority"`.
    pub fn is_protected(path: &str) -> bool {
        PROTECTED_GOVERNANCE_PATHS.iter().any(|&protected| {
            path == protected || path.starts_with(&format!("{}/", protected))
        })
    }

    /// Check whether an autonomous executor is permitted to modify `path`.
    /// Returns `Ok(())` when permitted.
    /// Returns `Err` when the path is protected and no valid token is present.
    ///
    /// Token validation in this phase:
    /// - check `now_secs < token.expires_at_secs` (else `OverrideTokenExpired`)
    /// - check `token.path == path` (else `ProtectedPath`)
    /// - signature verification is a stub: always `Ok` for now
    ///   (wire `urace-crypto::verify_ed25519` in a later phase)
    pub fn check_path(
        path: &str,
        override_token: Option<&HumanOverrideToken>,
        now_secs: u64,
    ) -> Result<(), GovernanceGuardError> {
        if !Self::is_protected(path) {
            return Ok(());
        }

        let token = override_token.ok_or_else(|| GovernanceGuardError::ProtectedPath {
            path: path.to_owned(),
        })?;

        if now_secs >= token.expires_at_secs {
            return Err(GovernanceGuardError::OverrideTokenExpired);
        }

        if token.path != path {
            return Err(GovernanceGuardError::ProtectedPath {
                path: path.to_owned(),
            });
        }

        // TODO: wire urace-crypto::verify_ed25519 — Phase 3
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_token(path: &str, expires_at_secs: u64) -> HumanOverrideToken {
        HumanOverrideToken {
            token_id: "test-token-id".to_owned(),
            path: path.to_owned(),
            issued_at_secs: 1000,
            expires_at_secs,
            signature_hex: "deadbeef".to_owned(),
        }
    }

    #[test]
    fn unprotected_path_always_allowed() {
        assert!(GovernanceGuard::check_path("logs", None, 9999).is_ok());
    }

    #[test]
    fn protected_path_without_token_denied() {
        let err = GovernanceGuard::check_path("authority", None, 9999).unwrap_err();
        assert!(matches!(err, GovernanceGuardError::ProtectedPath { .. }));
    }

    #[test]
    fn protected_path_with_expired_token_denied() {
        let token = make_token("authority", 500);
        let err = GovernanceGuard::check_path("authority", Some(&token), 1000).unwrap_err();
        assert!(matches!(err, GovernanceGuardError::OverrideTokenExpired));
    }

    #[test]
    fn is_protected_matches_exact() {
        assert!(GovernanceGuard::is_protected("intent"));
    }

    #[test]
    fn is_protected_matches_prefix() {
        assert!(GovernanceGuard::is_protected("authority/policy"));
    }

    #[test]
    fn is_protected_does_not_match_partial() {
        // "authorities" shares a prefix string with "authority" but is NOT
        // a protected path: prefix matching requires a trailing "/" separator.
        assert!(!GovernanceGuard::is_protected("authorities"));
    }

    #[test]
    fn protected_path_with_valid_token_allowed() {
        let token = make_token("authority", 2000);
        assert!(GovernanceGuard::check_path("authority", Some(&token), 1000).is_ok());
    }
}
