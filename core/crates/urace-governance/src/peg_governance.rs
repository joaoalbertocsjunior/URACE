//! Peg change timelock enforcement.
//!
//! Proposals to change `PegConfig::lightning_sats_per_ucr_unit` or
//! `PegConfig::stablecoin_units_per_ucr_unit` must set `activation_epoch >=
//! current_epoch + peg_change_timelock_epochs` before they may be activated.
//!
//! Existing entitlements carry a `peg_rate` snapshot from their
//! `SettlementInstruction` and settle at the peg-of-record — they are NOT
//! retroactively repriced when the peg changes.

use thiserror::Error;

/// Error returned when a peg change proposal violates the timelock.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PegTimelockError {
    #[error(
        "peg change proposal activation_epoch ({activation_epoch}) is too soon: \
         must be >= current_epoch ({current_epoch}) + timelock ({timelock_epochs}) = {earliest}"
    )]
    TimelockNotMet {
        activation_epoch: u64,
        current_epoch: u64,
        timelock_epochs: u64,
        earliest: u64,
    },
}

/// A proposal to change one or both peg rates.
///
/// Fields are `Option` — `None` means "no change to this rail's rate".
#[derive(Debug, Clone)]
pub struct PegChangeProposal {
    /// Proposed new satoshis per UCR base unit (None = unchanged).
    pub new_lightning_sats_per_ucr_unit: Option<u64>,
    /// Proposed new stablecoin units per UCR base unit (None = unchanged).
    pub new_stablecoin_units_per_ucr_unit: Option<u64>,
    /// Epoch at which the new rate activates if the proposal passes.
    pub activation_epoch: u64,
}

/// Validate that a peg change proposal respects the governance timelock.
///
/// The proposal must not change any peg rate unless `activation_epoch >=
/// current_epoch + peg_change_timelock_epochs`. Proposals that change neither
/// rate always pass (they are no-ops and need no timelock).
///
/// Returns `Ok(())` when the proposal is valid, `Err(PegTimelockError)` otherwise.
pub fn check_peg_change_timelock(
    proposal: &PegChangeProposal,
    current_epoch: u64,
    peg_change_timelock_epochs: u64,
) -> Result<(), PegTimelockError> {
    let changes_peg = proposal.new_lightning_sats_per_ucr_unit.is_some()
        || proposal.new_stablecoin_units_per_ucr_unit.is_some();

    if !changes_peg {
        return Ok(());
    }

    let earliest = current_epoch.saturating_add(peg_change_timelock_epochs);
    if proposal.activation_epoch < earliest {
        return Err(PegTimelockError::TimelockNotMet {
            activation_epoch: proposal.activation_epoch,
            current_epoch,
            timelock_epochs: peg_change_timelock_epochs,
            earliest,
        });
    }
    Ok(())
}

/// A governance proposal to change the pool reserve ratio.
///
/// The reserve ratio (`pool_balance × peg_rate ≥ outstanding × reserve_ratio`) is the
/// only governance-controlled supply parameter. Raising it makes the system more
/// conservative; lowering it allows more UCR issuance per real-money unit.
///
/// Uses the same timelock as `PegChangeProposal` to prevent surprise dilution.
#[derive(Debug, Clone)]
pub struct ReserveRatioChangeProposal {
    /// Proposed new reserve ratio (e.g. 1.1 = 110%).
    pub new_reserve_ratio: f64,
    /// Epoch at which the new ratio activates if the proposal passes.
    pub activation_epoch: u64,
}

/// Validate that a reserve ratio change proposal respects the governance timelock.
pub fn check_reserve_ratio_change_timelock(
    proposal: &ReserveRatioChangeProposal,
    current_epoch: u64,
    timelock_epochs: u64,
) -> Result<(), PegTimelockError> {
    if proposal.new_reserve_ratio <= 0.0 {
        return Err(PegTimelockError::TimelockNotMet {
            activation_epoch: proposal.activation_epoch,
            current_epoch,
            timelock_epochs,
            earliest: current_epoch.saturating_add(timelock_epochs),
        });
    }
    let earliest = current_epoch.saturating_add(timelock_epochs);
    if proposal.activation_epoch < earliest {
        return Err(PegTimelockError::TimelockNotMet {
            activation_epoch: proposal.activation_epoch,
            current_epoch,
            timelock_epochs,
            earliest,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposal(activation: u64) -> PegChangeProposal {
        PegChangeProposal {
            new_lightning_sats_per_ucr_unit: Some(2),
            new_stablecoin_units_per_ucr_unit: None,
            activation_epoch: activation,
        }
    }

    #[test]
    fn proposal_at_exact_earliest_epoch_passes() {
        // current=100, timelock=72 → earliest=172; activation=172 must pass.
        let p = proposal(172);
        assert!(check_peg_change_timelock(&p, 100, 72).is_ok());
    }

    #[test]
    fn proposal_after_earliest_epoch_passes() {
        let p = proposal(200);
        assert!(check_peg_change_timelock(&p, 100, 72).is_ok());
    }

    #[test]
    fn proposal_before_timelock_fails() {
        let p = proposal(150); // 150 < 172
        let err = check_peg_change_timelock(&p, 100, 72).unwrap_err();
        assert!(matches!(
            err,
            PegTimelockError::TimelockNotMet { earliest: 172, .. }
        ));
    }

    #[test]
    fn proposal_at_current_epoch_fails() {
        let p = proposal(100); // activation = current
        let err = check_peg_change_timelock(&p, 100, 72).unwrap_err();
        assert!(matches!(err, PegTimelockError::TimelockNotMet { .. }));
    }

    #[test]
    fn no_change_proposal_always_passes() {
        // No peg rate fields set → no timelock needed.
        let p = PegChangeProposal {
            new_lightning_sats_per_ucr_unit: None,
            new_stablecoin_units_per_ucr_unit: None,
            activation_epoch: 0, // immediate — but OK because no rate changes
        };
        assert!(check_peg_change_timelock(&p, 100, 72).is_ok());
    }

    #[test]
    fn stablecoin_only_change_also_needs_timelock() {
        let p = PegChangeProposal {
            new_lightning_sats_per_ucr_unit: None,
            new_stablecoin_units_per_ucr_unit: Some(50),
            activation_epoch: 100, // too soon
        };
        assert!(check_peg_change_timelock(&p, 100, 72).is_err());
    }

    #[test]
    fn timelock_zero_means_immediate_activation_allowed() {
        // Some protocols may set timelock=0 for a no-delay governance. Must pass.
        let p = proposal(100); // activation = current, timelock=0
        assert!(check_peg_change_timelock(&p, 100, 0).is_ok());
    }

    #[test]
    fn error_message_includes_earliest_epoch() {
        let p = proposal(150);
        let err = check_peg_change_timelock(&p, 100, 72).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("172"),
            "error message must include earliest epoch 172: {msg}"
        );
    }

    #[test]
    fn reserve_ratio_change_at_earliest_epoch_passes() {
        let p = ReserveRatioChangeProposal {
            new_reserve_ratio: 1.2,
            activation_epoch: 172,
        };
        assert!(check_reserve_ratio_change_timelock(&p, 100, 72).is_ok());
    }

    #[test]
    fn reserve_ratio_change_too_soon_fails() {
        let p = ReserveRatioChangeProposal {
            new_reserve_ratio: 1.2,
            activation_epoch: 150,
        };
        assert!(check_reserve_ratio_change_timelock(&p, 100, 72).is_err());
    }

    #[test]
    fn reserve_ratio_zero_or_negative_fails() {
        let p = ReserveRatioChangeProposal {
            new_reserve_ratio: 0.0,
            activation_epoch: 200,
        };
        assert!(check_reserve_ratio_change_timelock(&p, 100, 72).is_err());
    }
}
