//! G6 — Mode-flip exploit shut: vesting + JoinBond invariant.
//!
//! Attack: an actor accumulates a backlog of free MetaOnly claims. The
//! operator later flips a feature's scope `MetaOnly → Required`; without a
//! guard, every backlog claim would re-materialize as a Required mint with
//! no vesting delay, no bond, and no cost to the attacker.
//!
//! G6 installs the invariant: any `MetaOnly → Required` flip for a feature
//! with outstanding claims is refused unless
//! (a) the actor has posted a JoinBond ≥ `min_bond_units_at_flip`, AND
//! (b) a fresh vesting schedule with the full `vest_epochs` horizon can be
//!     opened for every re-classified claim (no "already vested" fast path).
//!
//! The reverse flip (`Required → MetaOnly`) is always allowed — downgrading
//! a feature to the free rail never creates fresh mint pressure.
//!
//! Pure policy: the caller persists bond + vesting ledgers; this module
//! only classifies.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urace_types::EconomyScope;

/// Policy knobs for flip guarding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeFlipConfig {
    /// Minimum JoinBond (in base UCR units) the flipping actor must have
    /// posted and still hold at flip time.
    pub min_bond_units_at_flip: u64,
    /// Vesting horizon applied to every re-classified claim.
    pub vest_epochs_after_flip: u64,
}

impl Default for ModeFlipConfig {
    fn default() -> Self {
        Self {
            min_bond_units_at_flip: 1_000_000_000, // 10 UCR (UNIT = 10^8)
            vest_epochs_after_flip: 90,
        }
    }
}

/// Snapshot the caller hands in to describe the pending flip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlipAttempt {
    pub actor_id: String,
    pub feature_hash: String,
    pub from_scope: EconomyScope,
    pub to_scope: EconomyScope,
    /// Number of backlog claims the actor has accumulated on `from_scope`
    /// for this feature. Zero when there's nothing to re-materialize.
    pub outstanding_claims: u64,
    /// Bond units currently held by the actor (not yet slashed/released).
    pub bond_units_held: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlipDecision {
    /// Flip may proceed. Caller MUST open a fresh vesting schedule with
    /// `vest_epochs_after_flip` for every one of `outstanding_claims`.
    Allow { vest_epochs_required: u64 },
    /// No backlog → trivial flip, no vesting required.
    AllowTrivial,
    /// Downgrade `Required → MetaOnly` → never gated.
    AllowDowngrade,
    /// Flip refused; `reason` explains which gate failed.
    Deny { reason: FlipDenyReason },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlipDenyReason {
    /// Bond below `min_bond_units_at_flip`.
    InsufficientBond { held: u64, required: u64 },
    /// Same-scope flip is a no-op and refused to flag caller logic errors.
    NoOpFlip,
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum ModeFlipError {
    #[error("empty actor or feature identifier")]
    EmptyIdentifier,
}

/// Classify a flip attempt.
pub fn classify_flip(
    attempt: &FlipAttempt,
    cfg: &ModeFlipConfig,
) -> Result<FlipDecision, ModeFlipError> {
    if attempt.actor_id.is_empty() || attempt.feature_hash.is_empty() {
        return Err(ModeFlipError::EmptyIdentifier);
    }
    if attempt.from_scope == attempt.to_scope {
        return Ok(FlipDecision::Deny {
            reason: FlipDenyReason::NoOpFlip,
        });
    }
    // Downgrade: no mint pressure, never gated.
    if attempt.from_scope == EconomyScope::Required && attempt.to_scope == EconomyScope::MetaOnly {
        return Ok(FlipDecision::AllowDowngrade);
    }
    // MetaOnly → Required with no backlog: still fine.
    if attempt.outstanding_claims == 0 {
        return Ok(FlipDecision::AllowTrivial);
    }
    // MetaOnly → Required WITH backlog: gated on bond.
    if attempt.bond_units_held < cfg.min_bond_units_at_flip {
        return Ok(FlipDecision::Deny {
            reason: FlipDenyReason::InsufficientBond {
                held: attempt.bond_units_held,
                required: cfg.min_bond_units_at_flip,
            },
        });
    }
    Ok(FlipDecision::Allow {
        vest_epochs_required: cfg.vest_epochs_after_flip,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn att(from: EconomyScope, to: EconomyScope, backlog: u64, bond: u64) -> FlipAttempt {
        FlipAttempt {
            actor_id: "alice".into(),
            feature_hash: "F1".into(),
            from_scope: from,
            to_scope: to,
            outstanding_claims: backlog,
            bond_units_held: bond,
        }
    }

    #[test]
    fn g6_downgrade_always_allowed() {
        let cfg = ModeFlipConfig::default();
        // Even with massive backlog and zero bond, Required→MetaOnly is fine.
        let got = classify_flip(
            &att(EconomyScope::Required, EconomyScope::MetaOnly, 1_000, 0),
            &cfg,
        )
        .unwrap();
        assert_eq!(got, FlipDecision::AllowDowngrade);
    }

    #[test]
    fn g6_upgrade_no_backlog_trivial() {
        let cfg = ModeFlipConfig::default();
        let got = classify_flip(
            &att(EconomyScope::MetaOnly, EconomyScope::Required, 0, 0),
            &cfg,
        )
        .unwrap();
        assert_eq!(got, FlipDecision::AllowTrivial);
    }

    #[test]
    fn g6_upgrade_with_backlog_and_sufficient_bond_allow() {
        let cfg = ModeFlipConfig::default();
        let got = classify_flip(
            &att(
                EconomyScope::MetaOnly,
                EconomyScope::Required,
                50,
                cfg.min_bond_units_at_flip,
            ),
            &cfg,
        )
        .unwrap();
        assert_eq!(
            got,
            FlipDecision::Allow {
                vest_epochs_required: 90
            }
        );
    }

    #[test]
    fn g6_upgrade_with_backlog_and_insufficient_bond_denied() {
        let cfg = ModeFlipConfig::default();
        let got = classify_flip(
            &att(
                EconomyScope::MetaOnly,
                EconomyScope::Required,
                50,
                cfg.min_bond_units_at_flip - 1,
            ),
            &cfg,
        )
        .unwrap();
        match got {
            FlipDecision::Deny {
                reason: FlipDenyReason::InsufficientBond { held, required },
            } => {
                assert_eq!(required, cfg.min_bond_units_at_flip);
                assert_eq!(held, cfg.min_bond_units_at_flip - 1);
            }
            other => panic!("expected InsufficientBond, got {:?}", other),
        }
    }

    #[test]
    fn g6_zero_bond_zero_backlog_still_trivial() {
        let cfg = ModeFlipConfig::default();
        let got = classify_flip(
            &att(EconomyScope::MetaOnly, EconomyScope::Required, 0, 0),
            &cfg,
        )
        .unwrap();
        assert_eq!(got, FlipDecision::AllowTrivial);
    }

    #[test]
    fn g6_noop_flip_denied() {
        let cfg = ModeFlipConfig::default();
        let got = classify_flip(
            &att(EconomyScope::Required, EconomyScope::Required, 0, 0),
            &cfg,
        )
        .unwrap();
        assert_eq!(
            got,
            FlipDecision::Deny {
                reason: FlipDenyReason::NoOpFlip
            }
        );
    }

    #[test]
    fn g6_empty_identifier_rejected() {
        let cfg = ModeFlipConfig::default();
        let mut a = att(EconomyScope::MetaOnly, EconomyScope::Required, 0, 0);
        a.actor_id = "".into();
        assert!(matches!(
            classify_flip(&a, &cfg),
            Err(ModeFlipError::EmptyIdentifier)
        ));

        let mut a = att(EconomyScope::MetaOnly, EconomyScope::Required, 0, 0);
        a.feature_hash = "".into();
        assert!(matches!(
            classify_flip(&a, &cfg),
            Err(ModeFlipError::EmptyIdentifier)
        ));
    }

    #[test]
    fn g6_custom_bond_threshold_respected() {
        let cfg = ModeFlipConfig {
            min_bond_units_at_flip: 42,
            vest_epochs_after_flip: 7,
        };
        // Just below threshold → deny.
        let got = classify_flip(
            &att(EconomyScope::MetaOnly, EconomyScope::Required, 1, 41),
            &cfg,
        )
        .unwrap();
        assert!(matches!(
            got,
            FlipDecision::Deny {
                reason: FlipDenyReason::InsufficientBond { .. }
            }
        ));
        // Exactly at threshold → allow, with the custom vest horizon.
        let got = classify_flip(
            &att(EconomyScope::MetaOnly, EconomyScope::Required, 1, 42),
            &cfg,
        )
        .unwrap();
        assert_eq!(
            got,
            FlipDecision::Allow {
                vest_epochs_required: 7
            }
        );
    }

    #[test]
    fn g6_large_backlog_does_not_overflow() {
        let cfg = ModeFlipConfig::default();
        let got = classify_flip(
            &att(
                EconomyScope::MetaOnly,
                EconomyScope::Required,
                u64::MAX,
                cfg.min_bond_units_at_flip,
            ),
            &cfg,
        )
        .unwrap();
        assert!(matches!(got, FlipDecision::Allow { .. }));
    }
}
