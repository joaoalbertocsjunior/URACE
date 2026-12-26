//! A9 — vUCR-meta governance credit split.
//!
//! The dual-rail economy splits governance into a **monetary (vUCR)** lane that
//! only paid-rail participants hold, and a **meta (vUCR-meta)** lane held by
//! anyone who stakes meta-rail reputation.
//!
//! # Lanes
//! - [`GovLane::Economy`]       — vUCR only. Opt-outs cannot vote.
//! - [`GovLane::Meta`]          — vUCR-meta only. Opt-outs vote here.
//! - [`GovLane::Constitutional`] — union of both (both ledgers count).
//!
//! The two ledgers are **never merged**: a separate [`MetaEscrowRegistry`]
//! keeps vUCR-meta positions, and [`eligible_voting_power`] routes by lane.
//! Opt-outs may hold a [`MetaVotingEscrow`] but can never hold a
//! [`VotingEscrow`](crate::voting_escrow::VotingEscrow), so their economy-lane
//! power is always zero by construction.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

use crate::voting_escrow::{EscrowRegistry, MAX_LOCK_EPOCHS, MIN_LOCK_EPOCHS};

/// Governance lane distinguishing which rail a proposal belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GovLane {
    /// Economy lane — vUCR only. Opt-outs cannot vote.
    Economy,
    /// Meta lane — vUCR-meta only. Opt-outs vote here.
    Meta,
    /// Constitutional — union of both lanes (both ledgers count).
    Constitutional,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum MetaEscrowError {
    #[error("peer '{0}' already has an active meta-escrow position")]
    AlreadyLocked(String),
    #[error("peer '{0}' has no meta-escrow position")]
    NotFound(String),
    #[error("lock duration {0} is out of range")]
    InvalidDuration(u64),
    #[error("stake {0} is below minimum (1)")]
    BelowMinimum(u64),
    #[error("meta-escrow for peer '{0}' has not yet reached its unlock epoch ({1})")]
    NotYetUnlockable(String, u64),
}

/// A vUCR-meta reputation-stake position.
///
/// Unlike [`VotingEscrow`](crate::voting_escrow::VotingEscrow), the stake is a
/// unit-less `rep_meta` scalar — it never maps to UCR base units and cannot be
/// redeemed through any ledger path. Enforced by type separation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetaVotingEscrow {
    pub peer_id: String,
    /// Reputation stake (rep_meta surprise-weighted score).
    pub locked_rep_meta: u64,
    pub lock_epoch: u64,
    pub unlock_epoch: u64,
}

impl MetaVotingEscrow {
    /// Linear-decay power — same curve as the economy lane.
    pub fn voting_power(&self, current_epoch: u64) -> f64 {
        if current_epoch >= self.unlock_epoch {
            return 0.0;
        }
        let remaining = (self.unlock_epoch - current_epoch) as f64;
        self.locked_rep_meta as f64 * remaining / MAX_LOCK_EPOCHS as f64
    }

    pub fn is_expired(&self, current_epoch: u64) -> bool {
        current_epoch >= self.unlock_epoch
    }
}

/// vUCR-meta ledger. Disjoint from [`EscrowRegistry`] by type.
#[derive(Debug, Default)]
pub struct MetaEscrowRegistry {
    positions: HashMap<String, MetaVotingEscrow>,
}

impl MetaEscrowRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn lock(
        &mut self,
        peer_id: &str,
        rep_meta_stake: u64,
        lock_duration: u64,
        current_epoch: u64,
    ) -> Result<&MetaVotingEscrow, MetaEscrowError> {
        if self.positions.contains_key(peer_id) {
            return Err(MetaEscrowError::AlreadyLocked(peer_id.to_owned()));
        }
        if !(MIN_LOCK_EPOCHS..=MAX_LOCK_EPOCHS).contains(&lock_duration) {
            return Err(MetaEscrowError::InvalidDuration(lock_duration));
        }
        if rep_meta_stake == 0 {
            return Err(MetaEscrowError::BelowMinimum(rep_meta_stake));
        }
        let escrow = MetaVotingEscrow {
            peer_id: peer_id.to_owned(),
            locked_rep_meta: rep_meta_stake,
            lock_epoch: current_epoch,
            unlock_epoch: current_epoch + lock_duration,
        };
        self.positions.insert(peer_id.to_owned(), escrow);
        Ok(self.positions.get(peer_id).unwrap())
    }

    pub fn unlock(
        &mut self,
        peer_id: &str,
        current_epoch: u64,
    ) -> Result<u64, MetaEscrowError> {
        let escrow = self
            .positions
            .get(peer_id)
            .ok_or_else(|| MetaEscrowError::NotFound(peer_id.to_owned()))?;
        if !escrow.is_expired(current_epoch) {
            return Err(MetaEscrowError::NotYetUnlockable(
                peer_id.to_owned(),
                escrow.unlock_epoch,
            ));
        }
        let amount = escrow.locked_rep_meta;
        self.positions.remove(peer_id);
        Ok(amount)
    }

    pub fn voting_power(&self, peer_id: &str, current_epoch: u64) -> f64 {
        self.positions
            .get(peer_id)
            .map(|e| e.voting_power(current_epoch))
            .unwrap_or(0.0)
    }

    pub fn get(&self, peer_id: &str) -> Option<&MetaVotingEscrow> {
        self.positions.get(peer_id)
    }
}

/// Route `(peer_id, current_epoch)` to the correct ledger(s) for `lane`.
///
/// This is the **only** public helper that reads both ledgers; it never
/// commingles their state. Each ledger is queried independently and the
/// results are summed only for `Constitutional`.
pub fn eligible_voting_power(
    main: &EscrowRegistry,
    meta: &MetaEscrowRegistry,
    peer_id: &str,
    current_epoch: u64,
    lane: GovLane,
) -> f64 {
    match lane {
        GovLane::Economy => main.voting_power(peer_id, current_epoch),
        GovLane::Meta => meta.voting_power(peer_id, current_epoch),
        GovLane::Constitutional => {
            main.voting_power(peer_id, current_epoch)
                + meta.voting_power(peer_id, current_epoch)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voting_escrow::MIN_LOCK_UCR;

    #[test]
    fn a9_meta_lock_grants_power() {
        let mut meta = MetaEscrowRegistry::new();
        meta.lock("peer-a", 100, MAX_LOCK_EPOCHS, 0).unwrap();
        let vp = meta.voting_power("peer-a", 0);
        assert!(vp > 0.0 && (vp - 100.0).abs() < 1e-6);
    }

    #[test]
    fn a9_optout_has_zero_economy_power_nonzero_meta_power() {
        // "opt-out" = never calls EscrowRegistry::lock, only MetaEscrowRegistry::lock.
        let main = EscrowRegistry::new();
        let mut meta = MetaEscrowRegistry::new();
        meta.lock("opt-out-peer", 500, MAX_LOCK_EPOCHS, 0).unwrap();

        assert_eq!(
            eligible_voting_power(&main, &meta, "opt-out-peer", 0, GovLane::Economy),
            0.0,
            "opt-out must have 0 economy-lane power"
        );
        let meta_power =
            eligible_voting_power(&main, &meta, "opt-out-peer", 0, GovLane::Meta);
        assert!(meta_power > 0.0, "opt-out must have meta-lane power");
    }

    #[test]
    fn a9_paid_has_economy_power_but_not_meta_without_meta_lock() {
        let mut main = EscrowRegistry::new();
        let meta = MetaEscrowRegistry::new();
        main.lock("paid", MIN_LOCK_UCR, MAX_LOCK_EPOCHS, 0).unwrap();

        let eco = eligible_voting_power(&main, &meta, "paid", 0, GovLane::Economy);
        assert!(eco > 0.0);
        assert_eq!(
            eligible_voting_power(&main, &meta, "paid", 0, GovLane::Meta),
            0.0,
            "paid-only peer must have 0 meta-lane power without a meta-lock"
        );
    }

    #[test]
    fn a9_constitutional_sums_both_lanes() {
        let mut main = EscrowRegistry::new();
        let mut meta = MetaEscrowRegistry::new();
        main.lock("dual", MIN_LOCK_UCR, MAX_LOCK_EPOCHS, 0).unwrap();
        meta.lock("dual", 42, MAX_LOCK_EPOCHS, 0).unwrap();

        let eco = eligible_voting_power(&main, &meta, "dual", 0, GovLane::Economy);
        let m = eligible_voting_power(&main, &meta, "dual", 0, GovLane::Meta);
        let c = eligible_voting_power(&main, &meta, "dual", 0, GovLane::Constitutional);
        assert!((c - (eco + m)).abs() < 1e-6);
    }

    #[test]
    fn a9_ledgers_never_merge_distinct_types() {
        // Compile-time proof: `VotingEscrow` and `MetaVotingEscrow` are distinct
        // types; swapping registries would fail to compile. Here we assert it
        // runtime-wise via disjoint storage.
        let main = EscrowRegistry::new();
        let mut meta = MetaEscrowRegistry::new();
        meta.lock("x", 1, 10, 0).unwrap();
        // Peer exists in meta registry …
        assert!(meta.get("x").is_some());
        // … but does NOT exist in the main economy registry.
        assert_eq!(main.voting_power("x", 0), 0.0);
    }

    #[test]
    fn a9_meta_double_lock_rejected() {
        let mut meta = MetaEscrowRegistry::new();
        meta.lock("y", 10, 10, 0).unwrap();
        assert!(matches!(
            meta.lock("y", 10, 10, 0),
            Err(MetaEscrowError::AlreadyLocked(ref s)) if s == "y"
        ));
    }
}
