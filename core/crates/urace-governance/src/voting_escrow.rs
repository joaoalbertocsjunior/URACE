//! vUCR voting escrow — Curve Finance veCRV adaptation.
//!
//! Lock UCR for 1–1461 epochs (days) to receive voting power proportional to
//! lock duration. Voting power decays linearly to zero at the unlock epoch.
//!
//! # Voting power formula
//! `vp = locked_ucr × (unlock_epoch − current_epoch) / MAX_LOCK_EPOCHS`
//!
//! At lock creation (`current_epoch == lock_epoch`):
//!   `vp = locked_ucr × lock_duration / MAX_LOCK_EPOCHS`
//! At `current_epoch == unlock_epoch`:
//!   `vp = 0`

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;
use urace_economics::UNIT;

/// Maximum lock duration: 4 years × 365.25 days ≈ 1461 epochs.
pub const MAX_LOCK_EPOCHS: u64 = 1_461;

/// Minimum lock duration (1 epoch = 1 day).
pub const MIN_LOCK_EPOCHS: u64 = 1;

/// Weekly checkpoint interval (7 epochs).
pub const CHECKPOINT_INTERVAL_EPOCHS: u64 = 7;

/// Minimum UCR that can be locked (1 UCR in base units).
pub const MIN_LOCK_UCR: u64 = UNIT;

#[derive(Debug, Error)]
pub enum EscrowError {
    #[error("peer '{0}' already has an active escrow position")]
    AlreadyLocked(String),
    #[error("peer '{0}' has no escrow position")]
    NotFound(String),
    #[error("lock duration {0} is out of range [{MIN_LOCK_EPOCHS}, {MAX_LOCK_EPOCHS}]")]
    InvalidDuration(u64),
    #[error("lock amount {0} is below minimum {MIN_LOCK_UCR}")]
    BelowMinimum(u64),
    #[error("escrow for peer '{0}' has not yet reached its unlock epoch ({1})")]
    NotYetUnlockable(String, u64),
}

/// A vUCR voting escrow position.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VotingEscrow {
    /// Owner's peer_id.
    pub peer_id: String,
    /// UCR base units locked.
    pub locked_ucr: u64,
    /// Epoch at which the lock was created.
    pub lock_epoch: u64,
    /// Epoch at which the lock expires and tokens can be withdrawn.
    pub unlock_epoch: u64,
}

impl VotingEscrow {
    /// Compute voting power at `current_epoch` using linear decay.
    ///
    /// Returns 0 if `current_epoch >= unlock_epoch`.
    pub fn voting_power(&self, current_epoch: u64) -> f64 {
        if current_epoch >= self.unlock_epoch {
            return 0.0;
        }
        let remaining = (self.unlock_epoch - current_epoch) as f64;
        self.locked_ucr as f64 * remaining / MAX_LOCK_EPOCHS as f64
    }

    /// Voting power capped at 10% of `total_vp` to limit whale influence (G4).
    pub fn voting_power_capped(&self, current_epoch: u64, total_vp: f64) -> f64 {
        let raw = self.voting_power(current_epoch);
        let cap = total_vp * 0.10;
        raw.min(cap)
    }

    /// True if the lock has expired at `current_epoch`.
    pub fn is_expired(&self, current_epoch: u64) -> bool {
        current_epoch >= self.unlock_epoch
    }

    /// Remaining lock duration in epochs.
    pub fn remaining_epochs(&self, current_epoch: u64) -> u64 {
        self.unlock_epoch.saturating_sub(current_epoch)
    }
}

/// A checkpoint record capturing total voting power at a specific epoch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointRecord {
    pub epoch: u64,
    /// Total vUCR voting power across all active positions at this epoch.
    pub total_voting_power: f64,
    /// Number of active escrow positions at this epoch.
    pub active_positions: usize,
}

/// In-memory registry of vUCR escrow positions.
///
/// One position per `peer_id`. Positions are created via `lock()` and
/// released via `unlock()` after the lock expires.
pub struct EscrowRegistry {
    positions: HashMap<String, VotingEscrow>,
    checkpoints: Vec<CheckpointRecord>,
    last_checkpoint_epoch: u64,
}

impl EscrowRegistry {
    pub fn new() -> Self {
        EscrowRegistry {
            positions: HashMap::new(),
            checkpoints: Vec::new(),
            last_checkpoint_epoch: 0,
        }
    }

    /// Lock `amount_ucr` for `lock_duration` epochs starting at `current_epoch`.
    ///
    /// # Errors
    /// - `AlreadyLocked` if the peer already has an active position.
    /// - `InvalidDuration` if `lock_duration` is outside `[MIN_LOCK_EPOCHS, MAX_LOCK_EPOCHS]`.
    /// - `BelowMinimum` if `amount_ucr < MIN_LOCK_UCR`.
    pub fn lock(
        &mut self,
        peer_id: &str,
        amount_ucr: u64,
        lock_duration: u64,
        current_epoch: u64,
    ) -> Result<&VotingEscrow, EscrowError> {
        if self.positions.contains_key(peer_id) {
            return Err(EscrowError::AlreadyLocked(peer_id.to_owned()));
        }
        if !(MIN_LOCK_EPOCHS..=MAX_LOCK_EPOCHS).contains(&lock_duration) {
            return Err(EscrowError::InvalidDuration(lock_duration));
        }
        if amount_ucr < MIN_LOCK_UCR {
            return Err(EscrowError::BelowMinimum(amount_ucr));
        }

        let escrow = VotingEscrow {
            peer_id: peer_id.to_owned(),
            locked_ucr: amount_ucr,
            lock_epoch: current_epoch,
            unlock_epoch: current_epoch + lock_duration,
        };
        self.positions.insert(peer_id.to_owned(), escrow);
        self.maybe_checkpoint(current_epoch);
        Ok(self.positions.get(peer_id).unwrap())
    }

    /// Release an expired escrow position for `peer_id`.
    ///
    /// Returns the amount of UCR unlocked.
    ///
    /// # Errors
    /// - `NotFound` if no position exists.
    /// - `NotYetUnlockable` if the lock has not yet expired.
    pub fn unlock(&mut self, peer_id: &str, current_epoch: u64) -> Result<u64, EscrowError> {
        let escrow = self
            .positions
            .get(peer_id)
            .ok_or_else(|| EscrowError::NotFound(peer_id.to_owned()))?;

        if !escrow.is_expired(current_epoch) {
            return Err(EscrowError::NotYetUnlockable(
                peer_id.to_owned(),
                escrow.unlock_epoch,
            ));
        }

        let amount = escrow.locked_ucr;
        self.positions.remove(peer_id);
        self.maybe_checkpoint(current_epoch);
        Ok(amount)
    }

    /// Voting power for `peer_id` at `current_epoch`. Returns 0 for unknown peers.
    pub fn voting_power(&self, peer_id: &str, current_epoch: u64) -> f64 {
        self.positions
            .get(peer_id)
            .map(|e| e.voting_power(current_epoch))
            .unwrap_or(0.0)
    }

    /// Total voting power across all active positions at `current_epoch`.
    pub fn total_voting_power(&self, current_epoch: u64) -> f64 {
        self.positions
            .values()
            .map(|e| e.voting_power(current_epoch))
            .sum()
    }

    /// Return all active (non-expired) escrow positions at `current_epoch`.
    pub fn active_positions(&self, current_epoch: u64) -> Vec<&VotingEscrow> {
        self.positions
            .values()
            .filter(|e| !e.is_expired(current_epoch))
            .collect()
    }

    /// Retrieve a position by `peer_id`.
    pub fn get(&self, peer_id: &str) -> Option<&VotingEscrow> {
        self.positions.get(peer_id)
    }

    /// All recorded checkpoints.
    pub fn checkpoints(&self) -> &[CheckpointRecord] {
        &self.checkpoints
    }

    /// Write a checkpoint if `CHECKPOINT_INTERVAL_EPOCHS` have elapsed since the last one.
    fn maybe_checkpoint(&mut self, current_epoch: u64) {
        if current_epoch < self.last_checkpoint_epoch + CHECKPOINT_INTERVAL_EPOCHS
            && self.last_checkpoint_epoch != 0
        {
            return;
        }
        let total_vp = self
            .positions
            .values()
            .map(|e| e.voting_power(current_epoch))
            .sum();
        let active = self
            .positions
            .values()
            .filter(|e| !e.is_expired(current_epoch))
            .count();
        self.checkpoints.push(CheckpointRecord {
            epoch: current_epoch,
            total_voting_power: total_vp,
            active_positions: active,
        });
        self.last_checkpoint_epoch = current_epoch;
    }

    /// Force a checkpoint at `current_epoch` regardless of interval.
    pub fn force_checkpoint(&mut self, current_epoch: u64) {
        let total_vp = self
            .positions
            .values()
            .map(|e| e.voting_power(current_epoch))
            .sum();
        let active = self
            .positions
            .values()
            .filter(|e| !e.is_expired(current_epoch))
            .count();
        self.checkpoints.push(CheckpointRecord {
            epoch: current_epoch,
            total_voting_power: total_vp,
            active_positions: active,
        });
        self.last_checkpoint_epoch = current_epoch;
    }
}

impl Default for EscrowRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE_UCR: u64 = UNIT;

    #[test]
    fn lock_and_voting_power_at_creation() {
        let mut reg = EscrowRegistry::new();
        reg.lock("peer-a", ONE_UCR, MAX_LOCK_EPOCHS, 0).unwrap();
        // At lock epoch with max duration, voting power = locked_ucr × max/max = locked_ucr.
        let vp = reg.voting_power("peer-a", 0);
        assert!(
            (vp - ONE_UCR as f64).abs() < 1.0,
            "vp at creation should equal locked_ucr, got {vp}"
        );
    }

    #[test]
    fn voting_power_decays_linearly() {
        let mut reg = EscrowRegistry::new();
        reg.lock("peer-b", ONE_UCR, MAX_LOCK_EPOCHS, 0).unwrap();
        // At the halfway epoch, remaining = MAX_LOCK_EPOCHS - (MAX_LOCK_EPOCHS / 2).
        // With MAX_LOCK_EPOCHS=1461 (odd), remaining = 1461 - 730 = 731.
        let half_epoch = MAX_LOCK_EPOCHS / 2;
        let remaining = MAX_LOCK_EPOCHS - half_epoch;
        let expected = ONE_UCR as f64 * remaining as f64 / MAX_LOCK_EPOCHS as f64;
        let vp_half = reg.voting_power("peer-b", half_epoch);
        assert!(
            (vp_half - expected).abs() < 1.0,
            "half-time vp should be ~{expected}, got {vp_half}"
        );
        // Also assert it is roughly half — strictly greater than a third, less than two-thirds.
        let one_ucr_f = ONE_UCR as f64;
        assert!(vp_half > one_ucr_f / 3.0 && vp_half < one_ucr_f * 2.0 / 3.0);
    }

    #[test]
    fn voting_power_zero_at_unlock() {
        let mut reg = EscrowRegistry::new();
        reg.lock("peer-c", ONE_UCR, MAX_LOCK_EPOCHS, 0).unwrap();
        let vp = reg.voting_power("peer-c", MAX_LOCK_EPOCHS);
        assert_eq!(vp, 0.0, "vp at unlock should be 0");
    }

    #[test]
    fn unlock_returns_correct_amount() {
        let mut reg = EscrowRegistry::new();
        reg.lock("peer-d", 5 * ONE_UCR, 10, 0).unwrap();
        let amount = reg.unlock("peer-d", 10).unwrap();
        assert_eq!(amount, 5 * ONE_UCR);
        assert!(reg.get("peer-d").is_none());
    }

    #[test]
    fn premature_unlock_is_error() {
        let mut reg = EscrowRegistry::new();
        reg.lock("peer-e", ONE_UCR, 100, 0).unwrap();
        assert!(matches!(
            reg.unlock("peer-e", 50),
            Err(EscrowError::NotYetUnlockable(_, _))
        ));
    }

    #[test]
    fn double_lock_is_error() {
        let mut reg = EscrowRegistry::new();
        reg.lock("peer-f", ONE_UCR, 10, 0).unwrap();
        assert!(matches!(
            reg.lock("peer-f", ONE_UCR, 10, 0),
            Err(EscrowError::AlreadyLocked(_))
        ));
    }

    #[test]
    fn invalid_duration_errors() {
        let mut reg = EscrowRegistry::new();
        assert!(matches!(
            reg.lock("peer-g", ONE_UCR, 0, 0),
            Err(EscrowError::InvalidDuration(0))
        ));
        assert!(matches!(
            reg.lock("peer-g", ONE_UCR, MAX_LOCK_EPOCHS + 1, 0),
            Err(EscrowError::InvalidDuration(_))
        ));
    }

    #[test]
    fn below_minimum_lock_errors() {
        let mut reg = EscrowRegistry::new();
        assert!(matches!(
            reg.lock("peer-h", MIN_LOCK_UCR - 1, 10, 0),
            Err(EscrowError::BelowMinimum(_))
        ));
    }

    #[test]
    fn total_voting_power_sums_all_positions() {
        let mut reg = EscrowRegistry::new();
        reg.lock("p1", ONE_UCR, MAX_LOCK_EPOCHS, 0).unwrap();
        reg.lock("p2", 2 * ONE_UCR, MAX_LOCK_EPOCHS, 0).unwrap();
        let total = reg.total_voting_power(0);
        // p1: ONE_UCR * 1 + p2: 2*ONE_UCR * 1 = 3 * ONE_UCR
        assert!(
            (total - 3.0 * ONE_UCR as f64).abs() < 1.0,
            "total vp = {total}"
        );
    }

    #[test]
    fn checkpoint_recorded_on_lock() {
        let mut reg = EscrowRegistry::new();
        reg.lock("peer-i", ONE_UCR, 10, 0).unwrap();
        assert!(
            !reg.checkpoints().is_empty(),
            "checkpoint should be recorded on first lock"
        );
    }

    #[test]
    fn unknown_peer_has_zero_voting_power() {
        let reg = EscrowRegistry::new();
        assert_eq!(reg.voting_power("unknown", 100), 0.0);
    }

    #[test]
    fn short_lock_has_less_voting_power() {
        let mut reg = EscrowRegistry::new();
        reg.lock("short", ONE_UCR, 100, 0).unwrap();
        reg.lock("long", ONE_UCR, MAX_LOCK_EPOCHS, 0).unwrap();
        let vp_short = reg.voting_power("short", 0);
        let vp_long = reg.voting_power("long", 0);
        assert!(
            vp_short < vp_long,
            "longer lock must have more voting power"
        );
    }

    #[test]
    fn vote_cap_limits_whale_influence() {
        let escrow = VotingEscrow {
            peer_id: "whale".to_owned(),
            locked_ucr: 10_000 * ONE_UCR,
            lock_epoch: 0,
            unlock_epoch: MAX_LOCK_EPOCHS,
        };
        let total_vp = 1_000.0 * ONE_UCR as f64;
        let capped = escrow.voting_power_capped(0, total_vp);
        assert!(capped <= total_vp * 0.10 + 1e-6);
    }
}
