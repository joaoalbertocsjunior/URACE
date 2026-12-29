//! M69 — Emergency fast-path governance vote.
//!
//! For critical incidents (security breach, protocol exploit, mass exit),
//! a reduced quorum with a time-boxed window allows faster governance action.
//!
//! **Safety invariant**: emergency votes may NOT change:
//! - `UNIT` constant
//! - `PEER_CAP`
//! - Authority boundary (§62z)
//! - Exit codes (75, 76)
//!
//! Emergency votes are limited to: protocol halt, quarantine peer list,
//! temporary mint freeze, emergency parameter rollback, and custody migration.

use crate::commit_reveal_vote;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Maximum window for an emergency vote (1 hour).
pub const EMERGENCY_VOTE_WINDOW_SECS: u64 = 3_600;

/// Reserved proposer identifier for automatic emergency votes triggered by TreasuryBreaker trips.
pub const AUTO_PROPOSER_ID: &str = "auto-proposer-treasury";

/// Reduced quorum for emergency votes (33% — still > 1/3 to prevent minority capture).
pub const EMERGENCY_QUORUM_FRACTION: f64 = 0.33;

/// Minimum proposer stake required to submit a non-AUTO proposal (1000 UCR).
pub const MIN_PROPOSER_STAKE_UCR_UNITS: u64 = 1_000 * 100_000_000;

/// Required slashable bond for a non-AUTO proposal (100 UCR).
pub const PROPOSAL_BOND_UCR_UNITS: u64 = 100 * 100_000_000;

/// Stricter quorum for CustodyMigration (50% of vUCR supply) — swaps core custody contracts.
pub const CUSTODY_MIGRATION_QUORUM_FRACTION: f64 = 0.50;

/// Minimum timelock for CustodyMigration (72 epochs ≈ 3 days at 1h/epoch).
pub const CUSTODY_MIGRATION_MIN_TIMELOCK_EPOCHS: u64 = 72;

/// Returns the required quorum fraction for a given emergency action type.
pub fn required_quorum_for_action(action: &EmergencyAction) -> f64 {
    match action {
        EmergencyAction::FreezeMinting => EMERGENCY_QUORUM_FRACTION,
        EmergencyAction::HaltProtocol => EMERGENCY_QUORUM_FRACTION,
        EmergencyAction::QuarantinePeerList { .. } => 0.25,
        EmergencyAction::RollbackParameter { .. } => 0.50,
        EmergencyAction::CustodyMigration { .. } => CUSTODY_MIGRATION_QUORUM_FRACTION,
    }
}

/// Returns the minimum voting window duration in seconds for a given action type.
pub fn min_voting_window_secs(action: &EmergencyAction) -> u64 {
    match action {
        EmergencyAction::FreezeMinting | EmergencyAction::HaltProtocol => {
            EMERGENCY_VOTE_WINDOW_SECS
        }
        EmergencyAction::QuarantinePeerList { .. } => 3_600,
        EmergencyAction::RollbackParameter { .. } => 172_800, // 2 days
        EmergencyAction::CustodyMigration { .. } => 604_800,  // 7 days
    }
}

/// Categories of emergency action permitted through the fast-path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmergencyAction {
    HaltProtocol,
    QuarantinePeerList {
        peers: Vec<String>,
    },
    FreezeMinting,
    RollbackParameter {
        parameter: String,
        revert_to: String,
    },
    /// Migrate to a new cold reserve contract and/or new hot multisig address.
    CustodyMigration {
        new_cold_reserve_address: String,
        new_hot_multisig_address: String,
        activation_epoch: u64,
        rationale: String,
    },
}

impl EmergencyAction {
    /// Returns `true` iff this action is a CustodyMigration (uses stricter quorum/timelock).
    pub fn is_custody_migration(&self) -> bool {
        matches!(self, EmergencyAction::CustodyMigration { .. })
    }

    /// Operation descriptor used by the PDP (`governance.emergency.<Variant>`).
    pub fn pdp_operation(&self) -> &'static str {
        match self {
            EmergencyAction::HaltProtocol => "governance.emergency.HaltProtocol",
            EmergencyAction::QuarantinePeerList { .. } => "governance.emergency.QuarantinePeerList",
            EmergencyAction::FreezeMinting => "governance.emergency.FreezeMinting",
            EmergencyAction::RollbackParameter { .. } => "governance.emergency.RollbackParameter",
            EmergencyAction::CustodyMigration { .. } => "governance.emergency.CustodyMigration",
        }
    }
}

/// Timelock validation error for emergency proposals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelockError {
    /// The activation window is shorter than the minimum timelock required for this action.
    BelowMinimum { required: u64, actual: u64 },
}

impl std::fmt::Display for TimelockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BelowMinimum { required, actual } => write!(
                f,
                "timelock below minimum: required {required} epochs, got {actual}"
            ),
        }
    }
}

impl std::error::Error for TimelockError {}

/// Validate that a CustodyMigration's activation epoch satisfies the minimum timelock.
///
/// Non-CustodyMigration actions are always valid at this layer.
pub fn validate_activation_timelock(
    action: &EmergencyAction,
    proposed_at_epoch: u64,
) -> Result<(), TimelockError> {
    if let EmergencyAction::CustodyMigration {
        activation_epoch, ..
    } = action
    {
        let delta = activation_epoch.saturating_sub(proposed_at_epoch);
        if delta < CUSTODY_MIGRATION_MIN_TIMELOCK_EPOCHS {
            return Err(TimelockError::BelowMinimum {
                required: CUSTODY_MIGRATION_MIN_TIMELOCK_EPOCHS,
                actual: delta,
            });
        }
    }
    Ok(())
}

/// Indicates whether an emergency proposal was submitted manually or automatically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmergencyProposalKind {
    Manual,
    AutomaticFromBreaker { breaker_id: String },
}

/// A single emergency vote cast by a governance participant.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmergencyVote {
    pub voter_id: String,
    pub action: EmergencyAction,
    pub cast_at_unix: u64,
}

/// An active emergency proposal.
#[derive(Debug)]
pub struct EmergencyProposal {
    pub proposal_id: String,
    /// Peer that submitted this proposal. Used to enforce proposer ≠ voter.
    pub proposer_id: String,
    pub action: EmergencyAction,
    pub initiated_at_unix: u64,
    /// Slashable bond posted by the proposer (UCR base units).
    pub proposer_bond_units: u64,
    votes: HashMap<String, EmergencyVote>,
    /// Accumulated vUCR voting power per voter (weighted tally).
    weighted_power: HashMap<String, f64>,
    pub kind: EmergencyProposalKind,
    /// Unix timestamp until which the commit phase is open.
    pub commit_phase_until_unix: u64,
    /// Unix timestamp until which the reveal phase is open.
    pub reveal_phase_until_unix: u64,
    /// Commit hashes submitted during the commit phase: peer_id → H(vote||salt||peer_id).
    pub commits: HashMap<String, [u8; 32]>,
}

impl EmergencyProposal {
    /// Create a new emergency proposal.
    ///
    /// Returns `Err` if `proposer_bond_units < PROPOSAL_BOND_UCR_UNITS` and
    /// the proposer is not `AUTO_PROPOSER_ID`.
    pub fn new(
        proposal_id: impl Into<String>,
        proposer_id: impl Into<String>,
        action: EmergencyAction,
        initiated_at_unix: u64,
    ) -> Result<Self, String> {
        Self::new_with_bond(
            proposal_id,
            proposer_id,
            action,
            initiated_at_unix,
            PROPOSAL_BOND_UCR_UNITS,
        )
    }

    /// Create a new emergency proposal with an explicit bond amount.
    pub fn new_with_bond(
        proposal_id: impl Into<String>,
        proposer_id: impl Into<String>,
        action: EmergencyAction,
        initiated_at_unix: u64,
        proposer_bond_units: u64,
    ) -> Result<Self, String> {
        let proposer_id = proposer_id.into();
        if proposer_id != AUTO_PROPOSER_ID && proposer_bond_units < PROPOSAL_BOND_UCR_UNITS {
            return Err(format!(
                "proposer bond {} < required {}",
                proposer_bond_units, PROPOSAL_BOND_UCR_UNITS
            ));
        }
        let commit_until = initiated_at_unix + EMERGENCY_VOTE_WINDOW_SECS / 2;
        let reveal_until = initiated_at_unix + EMERGENCY_VOTE_WINDOW_SECS;
        Ok(EmergencyProposal {
            proposal_id: proposal_id.into(),
            proposer_id,
            action,
            initiated_at_unix,
            proposer_bond_units,
            votes: HashMap::new(),
            weighted_power: HashMap::new(),
            kind: EmergencyProposalKind::Manual,
            commit_phase_until_unix: commit_until,
            reveal_phase_until_unix: reveal_until,
            commits: HashMap::new(),
        })
    }

    pub fn new_auto(
        proposal_id: impl Into<String>,
        action: EmergencyAction,
        initiated_at_unix: u64,
        proposer_id: &str,
        breaker_id: &str,
    ) -> Self {
        let commit_until = initiated_at_unix + EMERGENCY_VOTE_WINDOW_SECS / 2;
        let reveal_until = initiated_at_unix + EMERGENCY_VOTE_WINDOW_SECS;
        EmergencyProposal {
            proposal_id: proposal_id.into(),
            proposer_id: proposer_id.to_owned(),
            action,
            initiated_at_unix,
            proposer_bond_units: 0,
            votes: HashMap::new(),
            weighted_power: HashMap::new(),
            kind: EmergencyProposalKind::AutomaticFromBreaker {
                breaker_id: breaker_id.to_owned(),
            },
            commit_phase_until_unix: commit_until,
            reveal_phase_until_unix: reveal_until,
            commits: HashMap::new(),
        }
    }

    /// Factory for a `CustodyMigration` proposal from a human operator.
    pub fn new_custody_migration(
        proposed_by: String,
        new_cold: String,
        new_hot: String,
        activation_epoch: u64,
        rationale: String,
    ) -> Self {
        EmergencyProposal {
            proposal_id: uuid_like(&proposed_by, activation_epoch),
            proposer_id: proposed_by,
            action: EmergencyAction::CustodyMigration {
                new_cold_reserve_address: new_cold,
                new_hot_multisig_address: new_hot,
                activation_epoch,
                rationale,
            },
            initiated_at_unix: 0,
            proposer_bond_units: PROPOSAL_BOND_UCR_UNITS,
            votes: HashMap::new(),
            weighted_power: HashMap::new(),
            kind: EmergencyProposalKind::Manual,
            commit_phase_until_unix: EMERGENCY_VOTE_WINDOW_SECS / 2,
            reveal_phase_until_unix: EMERGENCY_VOTE_WINDOW_SECS,
            commits: HashMap::new(),
        }
    }

    /// Record a commit-phase hash for `peer_id`.
    ///
    /// Only the first commit per peer is accepted (idempotent, no replay).
    pub fn commit_vote(&mut self, peer_id: &str, commit_hash: [u8; 32]) {
        if !self.commits.contains_key(peer_id) {
            self.commits.insert(peer_id.to_string(), commit_hash);
        }
    }

    /// Reveal a previously committed vote.
    ///
    /// Returns `true` iff:
    /// 1. A commit exists for `peer_id`, and
    /// 2. `H(vote || salt || peer_id)` matches the stored commitment.
    ///
    /// On a valid reveal the weighted power is updated (placeholder weight 1.0;
    /// real vUCR weight must be supplied by callers that have access to the
    /// voting escrow registry).
    pub fn reveal_vote(&mut self, peer_id: &str, vote: bool, salt: &[u8; 32]) -> bool {
        if let Some(&expected) = self.commits.get(peer_id) {
            if commit_reveal_vote::reveal_vote(vote, salt, peer_id, expected) {
                if vote {
                    // Placeholder weight of 1.0; real weight comes from vUCR escrow.
                    self.cast_vote_weighted(peer_id, 1.0);
                }
                return true;
            }
        }
        false
    }

    /// Cast a flat vote (unweighted). Deduplicates by voter_id.
    pub fn cast_vote(&mut self, vote: EmergencyVote) {
        self.votes.entry(vote.voter_id.clone()).or_insert(vote);
    }

    /// Cast a weighted vote using the voter's vUCR voting power.
    ///
    /// First call for `peer_id` records `voting_power`; subsequent calls are
    /// ignored (same deduplication guarantee as `cast_vote`).
    /// A vote from the proposer is silently rejected — separation of duties (G6).
    pub fn cast_vote_weighted(&mut self, peer_id: &str, voting_power: f64) {
        if peer_id == self.proposer_id {
            return;
        }
        self.weighted_power
            .entry(peer_id.to_owned())
            .or_insert(voting_power);
    }

    /// Total accumulated vUCR voting power across all weighted votes.
    pub fn total_weighted_power(&self) -> f64 {
        self.weighted_power.values().sum()
    }

    /// Quorum fraction for this proposal — stricter for CustodyMigration.
    fn quorum_fraction(&self) -> f64 {
        if self.action.is_custody_migration() {
            CUSTODY_MIGRATION_QUORUM_FRACTION
        } else {
            EMERGENCY_QUORUM_FRACTION
        }
    }

    /// Returns `true` iff weighted quorum has been reached.
    ///
    /// Quorum threshold: `total_eligible_power × quorum_fraction(action)`.
    pub fn weighted_quorum_reached(&self, total_eligible_power: f64) -> bool {
        if total_eligible_power <= 0.0 {
            return false;
        }
        let threshold = total_eligible_power * self.quorum_fraction();
        self.total_weighted_power() >= threshold
    }

    /// Returns `true` iff the vote window is still open at `now_unix`.
    pub fn is_open(&self, now_unix: u64) -> bool {
        now_unix < self.initiated_at_unix + EMERGENCY_VOTE_WINDOW_SECS
    }

    /// Returns `true` iff the proposal has reached quorum given `total_eligible_voters`.
    pub fn quorum_reached(&self, total_eligible_voters: usize) -> bool {
        if total_eligible_voters == 0 {
            return false;
        }
        let required =
            ((total_eligible_voters as f64 * self.quorum_fraction()).ceil() as usize).max(2);
        self.votes.len() >= required
    }

    pub fn vote_count(&self) -> usize {
        self.votes.len()
    }

    pub fn weighted_voter_count(&self) -> usize {
        self.weighted_power.len()
    }
}

/// Deterministic pseudo-id from proposer + epoch — avoids pulling `uuid` into schema.
fn uuid_like(proposed_by: &str, epoch: u64) -> String {
    format!("custody-migration:{proposed_by}:{epoch}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emergency_quorum_requires_minimum_two() {
        let mut prop =
            EmergencyProposal::new("e1", "proposer-1", EmergencyAction::FreezeMinting, 1000)
                .unwrap();
        // With 3 eligible voters: ceil(3 * 0.33) = 1, but max(1, 2) = 2.
        prop.cast_vote(EmergencyVote {
            voter_id: "v1".into(),
            action: EmergencyAction::FreezeMinting,
            cast_at_unix: 1001,
        });
        assert!(!prop.quorum_reached(3), "1 vote out of 3 — below minimum 2");

        prop.cast_vote(EmergencyVote {
            voter_id: "v2".into(),
            action: EmergencyAction::FreezeMinting,
            cast_at_unix: 1002,
        });
        assert!(prop.quorum_reached(3), "2 votes — quorum reached");
    }

    #[test]
    fn emergency_vote_window_expires() {
        let prop = EmergencyProposal::new("e2", "proposer-1", EmergencyAction::HaltProtocol, 1000)
            .unwrap();
        assert!(prop.is_open(1000));
        assert!(prop.is_open(1000 + EMERGENCY_VOTE_WINDOW_SECS - 1));
        assert!(!prop.is_open(1000 + EMERGENCY_VOTE_WINDOW_SECS));
    }

    #[test]
    fn duplicate_votes_not_counted() {
        let mut prop =
            EmergencyProposal::new("e3", "proposer-1", EmergencyAction::FreezeMinting, 0).unwrap();
        for _ in 0..5 {
            prop.cast_vote(EmergencyVote {
                voter_id: "same-voter".into(),
                action: EmergencyAction::FreezeMinting,
                cast_at_unix: 1,
            });
        }
        assert_eq!(prop.vote_count(), 1);
    }

    #[test]
    fn weighted_quorum_requires_33_percent() {
        let mut prop =
            EmergencyProposal::new("e4", "proposer-1", EmergencyAction::FreezeMinting, 0).unwrap();
        // total eligible power = 300; threshold = 300 * 0.33 = 99
        prop.cast_vote_weighted("v1", 50.0);
        assert!(
            !prop.weighted_quorum_reached(300.0),
            "50/300 — below threshold"
        );
        prop.cast_vote_weighted("v2", 60.0); // total = 110
        assert!(
            prop.weighted_quorum_reached(300.0),
            "110/300 >= 99 — quorum reached"
        );
    }

    #[test]
    fn weighted_duplicate_not_counted() {
        let mut prop =
            EmergencyProposal::new("e5", "proposer-1", EmergencyAction::HaltProtocol, 0).unwrap();
        for _ in 0..5 {
            prop.cast_vote_weighted("same", 1_000.0);
        }
        assert_eq!(prop.weighted_voter_count(), 1);
        assert!((prop.total_weighted_power() - 1_000.0).abs() < 0.001);
    }

    #[test]
    fn zero_total_power_never_quorum() {
        let mut prop =
            EmergencyProposal::new("e6", "proposer-1", EmergencyAction::FreezeMinting, 0).unwrap();
        prop.cast_vote_weighted("v1", 1_000.0);
        assert!(!prop.weighted_quorum_reached(0.0));
    }

    #[test]
    fn custody_migration_quorum_requires_50_percent() {
        let mut prop = EmergencyProposal::new_custody_migration(
            "operator".into(),
            "0xCOLD".into(),
            "0xHOT".into(),
            200,
            "key rotation".into(),
        );
        // 110/300 clears the 33% bar but fails the 50% bar (150 required).
        prop.cast_vote_weighted("v1", 60.0);
        prop.cast_vote_weighted("v2", 50.0);
        assert!(
            !prop.weighted_quorum_reached(300.0),
            "110/300 < 50% — must not pass"
        );
        prop.cast_vote_weighted("v3", 40.0); // total = 150
        assert!(
            prop.weighted_quorum_reached(300.0),
            "150/300 = 50% — must pass"
        );
    }

    #[test]
    fn custody_migration_timelock_below_minimum_rejected() {
        let action = EmergencyAction::CustodyMigration {
            new_cold_reserve_address: "0xCOLD".into(),
            new_hot_multisig_address: "0xHOT".into(),
            activation_epoch: 100,
            rationale: "test".into(),
        };
        // 50-epoch delta is below the 72-epoch minimum.
        let result = validate_activation_timelock(&action, 50);
        assert!(matches!(result, Err(TimelockError::BelowMinimum { .. })));
    }

    #[test]
    fn custody_migration_timelock_at_minimum_accepted() {
        let action = EmergencyAction::CustodyMigration {
            new_cold_reserve_address: "0xCOLD".into(),
            new_hot_multisig_address: "0xHOT".into(),
            activation_epoch: 72,
            rationale: "test".into(),
        };
        assert!(validate_activation_timelock(&action, 0).is_ok());
    }

    #[test]
    fn non_custody_actions_bypass_timelock_check() {
        // FreezeMinting etc. are time-boxed by the 1h window, not by epoch timelock.
        let result = validate_activation_timelock(&EmergencyAction::FreezeMinting, 1_000_000);
        assert!(result.is_ok());
    }

    #[test]
    fn custody_migration_serde_roundtrip() {
        let action = EmergencyAction::CustodyMigration {
            new_cold_reserve_address: "0xCOLD123".into(),
            new_hot_multisig_address: "0xHOT456".into(),
            activation_epoch: 999,
            rationale: "scheduled rotation".into(),
        };
        let json = serde_json::to_string(&action).unwrap();
        let back: EmergencyAction = serde_json::from_str(&json).unwrap();
        assert_eq!(action, back);
    }

    #[test]
    fn unrevealed_commit_does_not_count() {
        use crate::commit_reveal_vote::commit_vote;
        let mut p =
            EmergencyProposal::new("cr-1", "proposer-1", EmergencyAction::FreezeMinting, 1000)
                .unwrap();
        let salt = [0u8; 32];
        p.commit_vote("alice", commit_vote(true, &salt, "alice"));
        assert_eq!(
            p.total_weighted_power(),
            0.0,
            "commit alone must not add power"
        );
        let revealed = p.reveal_vote("alice", true, &salt);
        assert!(revealed, "valid reveal must return true");
        assert!(
            p.total_weighted_power() > 0.0,
            "reveal must credit voting power"
        );
    }

    #[test]
    fn wrong_reveal_does_not_count() {
        use crate::commit_reveal_vote::commit_vote;
        let mut p =
            EmergencyProposal::new("cr-2", "proposer-1", EmergencyAction::FreezeMinting, 1000)
                .unwrap();
        let salt = [1u8; 32];
        let wrong_salt = [2u8; 32];
        p.commit_vote("bob", commit_vote(true, &salt, "bob"));
        let revealed = p.reveal_vote("bob", true, &wrong_salt);
        assert!(!revealed, "wrong salt must not reveal");
        assert_eq!(
            p.total_weighted_power(),
            0.0,
            "failed reveal must not add power"
        );
    }

    #[test]
    fn no_commit_reveal_is_rejected() {
        let mut p =
            EmergencyProposal::new("cr-3", "proposer-1", EmergencyAction::FreezeMinting, 1000)
                .unwrap();
        let salt = [3u8; 32];
        // No commit registered — reveal must fail.
        let revealed = p.reveal_vote("carol", true, &salt);
        assert!(!revealed, "reveal without prior commit must return false");
        assert_eq!(p.total_weighted_power(), 0.0);
    }

    #[test]
    fn pdp_operation_strings_cover_all_variants() {
        assert_eq!(
            EmergencyAction::HaltProtocol.pdp_operation(),
            "governance.emergency.HaltProtocol"
        );
        assert_eq!(
            EmergencyAction::FreezeMinting.pdp_operation(),
            "governance.emergency.FreezeMinting"
        );
        let cm = EmergencyAction::CustodyMigration {
            new_cold_reserve_address: "a".into(),
            new_hot_multisig_address: "b".into(),
            activation_epoch: 1,
            rationale: "x".into(),
        };
        assert_eq!(cm.pdp_operation(), "governance.emergency.CustodyMigration");
    }

    #[test]
    fn proposer_self_vote_is_rejected() {
        let mut prop =
            EmergencyProposal::new("e7", "proposer-1", EmergencyAction::FreezeMinting, 0).unwrap();
        prop.cast_vote_weighted("proposer-1", 100.0);
        assert_eq!(prop.total_weighted_power(), 0.0);
    }

    #[test]
    fn proposal_without_bond_is_rejected() {
        let r = EmergencyProposal::new_with_bond("e8", "p1", EmergencyAction::FreezeMinting, 0, 0);
        assert!(r.is_err());
    }

    #[test]
    fn auto_proposer_exempt_from_bond() {
        let r = EmergencyProposal::new_with_bond(
            "e9",
            AUTO_PROPOSER_ID,
            EmergencyAction::FreezeMinting,
            0,
            0,
        );
        assert!(r.is_ok());
    }

    #[test]
    fn freeze_minting_uses_emergency_window() {
        assert_eq!(
            min_voting_window_secs(&EmergencyAction::FreezeMinting),
            EMERGENCY_VOTE_WINDOW_SECS
        );
    }

    #[test]
    fn custody_migration_requires_long_window() {
        let cm = EmergencyAction::CustodyMigration {
            new_cold_reserve_address: "a".into(),
            new_hot_multisig_address: "b".into(),
            activation_epoch: 100,
            rationale: "r".into(),
        };
        assert!(min_voting_window_secs(&cm) >= 86_400 * 7);
    }

    #[test]
    fn rollback_parameter_uses_two_day_window() {
        let r = EmergencyAction::RollbackParameter {
            parameter: "x".into(),
            revert_to: "y".into(),
        };
        assert_eq!(min_voting_window_secs(&r), 172_800);
    }
}
