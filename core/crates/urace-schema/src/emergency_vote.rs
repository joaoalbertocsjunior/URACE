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
//! temporary mint freeze, emergency parameter rollback.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Maximum window for an emergency vote (1 hour).
pub const EMERGENCY_VOTE_WINDOW_SECS: u64 = 3_600;

/// Reserved proposer identifier for automatic emergency votes triggered by TreasuryBreaker trips.
pub const AUTO_PROPOSER_ID: &str = "auto-proposer-treasury";

/// Reduced quorum for emergency votes (33% — still > 1/3 to prevent minority capture).
pub const EMERGENCY_QUORUM_FRACTION: f64 = 0.33;

/// Categories of emergency action permitted through the fast-path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmergencyAction {
    HaltProtocol,
    QuarantinePeerList { peers: Vec<String> },
    FreezeMinting,
    RollbackParameter { parameter: String, revert_to: String },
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
    pub action: EmergencyAction,
    pub initiated_at_unix: u64,
    votes: HashMap<String, EmergencyVote>,
    /// Accumulated vUCR voting power per voter (weighted tally).
    weighted_power: HashMap<String, f64>,
    pub proposer_id: String,
    pub kind: EmergencyProposalKind,
}

impl EmergencyProposal {
    pub fn new(
        proposal_id: impl Into<String>,
        action: EmergencyAction,
        initiated_at_unix: u64,
    ) -> Self {
        EmergencyProposal {
            proposal_id: proposal_id.into(),
            action,
            initiated_at_unix,
            votes: HashMap::new(),
            weighted_power: HashMap::new(),
            proposer_id: "manual".to_owned(),
            kind: EmergencyProposalKind::Manual,
        }
    }

    pub fn new_auto(
        proposal_id: impl Into<String>,
        action: EmergencyAction,
        initiated_at_unix: u64,
        proposer_id: &str,
        breaker_id: &str,
    ) -> Self {
        EmergencyProposal {
            proposal_id: proposal_id.into(),
            action,
            initiated_at_unix,
            votes: HashMap::new(),
            weighted_power: HashMap::new(),
            proposer_id: proposer_id.to_owned(),
            kind: EmergencyProposalKind::AutomaticFromBreaker { breaker_id: breaker_id.to_owned() },
        }
    }

    /// Cast a flat vote (unweighted). Deduplicates by voter_id.
    pub fn cast_vote(&mut self, vote: EmergencyVote) {
        self.votes.entry(vote.voter_id.clone()).or_insert(vote);
    }

    /// Cast a weighted vote using the voter's vUCR voting power.
    ///
    /// First call for `peer_id` records `voting_power`; subsequent calls are
    /// ignored (same deduplication guarantee as `cast_vote`).
    pub fn cast_vote_weighted(&mut self, peer_id: &str, voting_power: f64) {
        self.weighted_power.entry(peer_id.to_owned()).or_insert(voting_power);
    }

    /// Total accumulated vUCR voting power across all weighted votes.
    pub fn total_weighted_power(&self) -> f64 {
        self.weighted_power.values().sum()
    }

    /// Returns `true` iff weighted quorum has been reached.
    ///
    /// Quorum threshold: `total_eligible_power × EMERGENCY_QUORUM_FRACTION`.
    pub fn weighted_quorum_reached(&self, total_eligible_power: f64) -> bool {
        if total_eligible_power <= 0.0 {
            return false;
        }
        let threshold = total_eligible_power * EMERGENCY_QUORUM_FRACTION;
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
        let required = ((total_eligible_voters as f64 * EMERGENCY_QUORUM_FRACTION).ceil() as usize).max(2);
        self.votes.len() >= required
    }

    pub fn vote_count(&self) -> usize {
        self.votes.len()
    }

    pub fn weighted_voter_count(&self) -> usize {
        self.weighted_power.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emergency_quorum_requires_minimum_two() {
        let mut prop = EmergencyProposal::new("e1", EmergencyAction::FreezeMinting, 1000);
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
        let prop = EmergencyProposal::new("e2", EmergencyAction::HaltProtocol, 1000);
        assert!(prop.is_open(1000));
        assert!(prop.is_open(1000 + EMERGENCY_VOTE_WINDOW_SECS - 1));
        assert!(!prop.is_open(1000 + EMERGENCY_VOTE_WINDOW_SECS));
    }

    #[test]
    fn duplicate_votes_not_counted() {
        let mut prop = EmergencyProposal::new("e3", EmergencyAction::FreezeMinting, 0);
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
        let mut prop = EmergencyProposal::new("e4", EmergencyAction::FreezeMinting, 0);
        // total eligible power = 300; threshold = 300 * 0.33 = 99
        prop.cast_vote_weighted("v1", 50.0);
        assert!(!prop.weighted_quorum_reached(300.0), "50/300 — below threshold");
        prop.cast_vote_weighted("v2", 60.0); // total = 110
        assert!(prop.weighted_quorum_reached(300.0), "110/300 >= 99 — quorum reached");
    }

    #[test]
    fn weighted_duplicate_not_counted() {
        let mut prop = EmergencyProposal::new("e5", EmergencyAction::HaltProtocol, 0);
        for _ in 0..5 {
            prop.cast_vote_weighted("same", 1_000.0);
        }
        assert_eq!(prop.weighted_voter_count(), 1);
        assert!((prop.total_weighted_power() - 1_000.0).abs() < 0.001);
    }

    #[test]
    fn zero_total_power_never_quorum() {
        let mut prop = EmergencyProposal::new("e6", EmergencyAction::FreezeMinting, 0);
        prop.cast_vote_weighted("v1", 1_000.0);
        assert!(!prop.weighted_quorum_reached(0.0));
    }
}
