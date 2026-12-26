//! D1 — Scope-aware escrow hiring gate and refund path.
//!
//! The vanilla [`EscrowRecord`](crate::escrow_guard::EscrowRecord) state
//! machine is scope-agnostic: it does not know whether the asset being hired
//! sits on the paid UCR rail or the free MetaOnly rail. D1 adds a thin gate in
//! front of it so a MetaOnly consumer never lands in a UCR-escrow pathway and
//! a cross-scope mix (requester vs. asset) is denied at `open` time.
//!
//! # Rules
//! 1. **Requester must be on the paid rail.** A [`EconomyScope::MetaOnly`]
//!    requester has no UCR to lock — denied.
//! 2. **Asset must be on the paid rail.** A [`EconomyScope::MetaOnly`] asset
//!    does not accept UCR consideration — denied.
//! 3. **Scope-flip refund.** If an escrow was opened against a Required asset
//!    and the asset later taints to MetaOnly (e.g. a dependency downgraded),
//!    the escrow must refund to the funder rather than release to the hired
//!    peer.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_types::EconomyScope;

/// Outcome of [`ScopeEscrowGate::check_open`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpenDecision {
    /// Escrow may be opened.
    Allow,
    /// Escrow must not be opened.
    Deny(String),
}

/// Outcome of [`ScopeEscrowGate::check_asset_flip`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlipDecision {
    /// Asset scope unchanged or still eligible — release path remains valid.
    Release,
    /// Asset scope downgraded from `Required` to `MetaOnly` — refund funder.
    Refund(String),
}

/// Errors surfaced by the gate.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ScopeEscrowError {
    /// `amount_ucr` must be strictly positive.
    #[error("escrow amount must be > 0 (got {0})")]
    NonPositiveAmount(i64),
}

/// Pure scope-aware pre-check for escrow hiring.
#[derive(Debug, Default, Clone, Copy)]
pub struct ScopeEscrowGate;

impl ScopeEscrowGate {
    /// Decide whether an escrow may be opened for `(requester, asset)` scopes
    /// with the given UCR amount.
    pub fn check_open(
        requester_scope: EconomyScope,
        asset_scope: EconomyScope,
        amount_ucr: i64,
    ) -> Result<OpenDecision, ScopeEscrowError> {
        if amount_ucr <= 0 {
            return Err(ScopeEscrowError::NonPositiveAmount(amount_ucr));
        }
        if requester_scope == EconomyScope::MetaOnly {
            return Ok(OpenDecision::Deny(
                "MetaOnly requester cannot open a UCR escrow".to_string(),
            ));
        }
        if asset_scope == EconomyScope::MetaOnly {
            return Ok(OpenDecision::Deny(
                "MetaOnly asset is not eligible for UCR escrow".to_string(),
            ));
        }
        Ok(OpenDecision::Allow)
    }

    /// Decide whether a still-pending escrow opened against
    /// `original_asset_scope` should refund after the asset tainted to
    /// `current_asset_scope`.
    pub fn check_asset_flip(
        original_asset_scope: EconomyScope,
        current_asset_scope: EconomyScope,
    ) -> FlipDecision {
        match (original_asset_scope, current_asset_scope) {
            (EconomyScope::Required, EconomyScope::MetaOnly) => FlipDecision::Refund(
                "asset flipped Required → MetaOnly after escrow opened".to_string(),
            ),
            _ => FlipDecision::Release,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d1_allow_required_requester_required_asset() {
        let d = ScopeEscrowGate::check_open(
            EconomyScope::Required,
            EconomyScope::Required,
            100,
        )
        .unwrap();
        assert_eq!(d, OpenDecision::Allow);
    }

    #[test]
    fn d1_deny_meta_only_requester() {
        let d = ScopeEscrowGate::check_open(
            EconomyScope::MetaOnly,
            EconomyScope::Required,
            100,
        )
        .unwrap();
        assert!(matches!(d, OpenDecision::Deny(_)));
    }

    #[test]
    fn d1_deny_meta_only_asset() {
        let d = ScopeEscrowGate::check_open(
            EconomyScope::Required,
            EconomyScope::MetaOnly,
            100,
        )
        .unwrap();
        assert!(matches!(d, OpenDecision::Deny(_)));
    }

    #[test]
    fn d1_deny_both_meta_only() {
        let d = ScopeEscrowGate::check_open(
            EconomyScope::MetaOnly,
            EconomyScope::MetaOnly,
            100,
        )
        .unwrap();
        assert!(matches!(d, OpenDecision::Deny(_)));
    }

    #[test]
    fn d1_non_positive_amount_errors() {
        let err = ScopeEscrowGate::check_open(
            EconomyScope::Required,
            EconomyScope::Required,
            0,
        )
        .unwrap_err();
        assert_eq!(err, ScopeEscrowError::NonPositiveAmount(0));
        let err = ScopeEscrowGate::check_open(
            EconomyScope::Required,
            EconomyScope::Required,
            -1,
        )
        .unwrap_err();
        assert_eq!(err, ScopeEscrowError::NonPositiveAmount(-1));
    }

    #[test]
    fn d1_asset_flip_required_to_meta_only_refunds() {
        let f = ScopeEscrowGate::check_asset_flip(
            EconomyScope::Required,
            EconomyScope::MetaOnly,
        );
        assert!(matches!(f, FlipDecision::Refund(_)));
    }

    #[test]
    fn d1_asset_flip_unchanged_releases() {
        for scope in [EconomyScope::Required, EconomyScope::MetaOnly] {
            assert_eq!(
                ScopeEscrowGate::check_asset_flip(scope, scope),
                FlipDecision::Release
            );
        }
    }

    #[test]
    fn d1_asset_flip_meta_to_required_releases() {
        // An upgrade from MetaOnly to Required cannot happen for a live
        // escrow (escrow could not have been opened against a MetaOnly
        // asset in the first place) — but the gate must still return
        // Release so an upstream scope-merge bug does not spuriously
        // trigger a refund.
        let f = ScopeEscrowGate::check_asset_flip(
            EconomyScope::MetaOnly,
            EconomyScope::Required,
        );
        assert_eq!(f, FlipDecision::Release);
    }
}
