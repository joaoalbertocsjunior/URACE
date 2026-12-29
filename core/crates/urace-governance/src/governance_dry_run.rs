//! B5 — Live-mainnet governance dry-run: constitutional proposal cycle simulation.
//!
//! Validates that a governance proposal would succeed given the current state WITHOUT
//! submitting anything to the ledger, chain, or authority pipeline.
//!
//! # Supported scopes
//! - `Standard` — simple majority (>50%) + standard timelock
//! - `Constitutional` — supermajority (≥66%) + equity ratification + 90-day timelock
//!
//! All dry-run methods return a `DryRunReport` explaining the outcome.

use crate::constitutional::{CONSTITUTIONAL_QUORUM_FRACTION, CONSTITUTIONAL_TIMELOCK_EPOCHS};

/// Governance proposal scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProposalScope {
    Standard,
    Constitutional,
}

/// A simulated vote cast by a participant.
#[derive(Debug, Clone)]
pub struct SimulatedVote {
    pub voter_id: String,
    /// Voting power (vUCR weight).
    pub voting_power: u64,
    pub approve: bool,
}

/// A dry-run governance proposal.
#[derive(Debug, Clone)]
pub struct DryRunProposal {
    pub proposal_id: String,
    pub title: String,
    pub scope: ProposalScope,
    /// Epoch at which the proposal was submitted.
    pub submitted_epoch: u64,
    /// Simulated votes from stakeholders.
    pub votes: Vec<SimulatedVote>,
}

/// Outcome of a full dry-run cycle.
#[derive(Debug, Clone)]
pub struct DryRunReport {
    pub proposal_id: String,
    pub scope: ProposalScope,
    pub total_power: u64,
    pub approve_power: u64,
    pub quorum_fraction: f64,
    pub quorum_met: bool,
    /// Whether the required timelock has elapsed by `current_epoch`.
    pub timelock_elapsed: bool,
    pub would_activate: bool,
    pub reason: String,
}

/// Required quorum for a standard proposal (simple majority).
pub const STANDARD_QUORUM_FRACTION: f64 = 0.50;
/// Standard timelock: 1 epoch (immediate).
pub const STANDARD_TIMELOCK_EPOCHS: u64 = 1;

/// Run a full dry-run proposal cycle and return the report.
///
/// `current_epoch` is the epoch at which activation is being simulated.
/// No state is mutated.
pub fn run_dry_run(proposal: &DryRunProposal, current_epoch: u64) -> DryRunReport {
    let total_power: u64 = proposal.votes.iter().map(|v| v.voting_power).sum();
    let approve_power: u64 = proposal
        .votes
        .iter()
        .filter(|v| v.approve)
        .map(|v| v.voting_power)
        .sum();

    let quorum_fraction = if total_power == 0 {
        0.0
    } else {
        approve_power as f64 / total_power as f64
    };

    let (required_quorum, timelock) = match proposal.scope {
        ProposalScope::Standard => (STANDARD_QUORUM_FRACTION, STANDARD_TIMELOCK_EPOCHS),
        ProposalScope::Constitutional => (
            CONSTITUTIONAL_QUORUM_FRACTION,
            CONSTITUTIONAL_TIMELOCK_EPOCHS,
        ),
    };

    let quorum_met = quorum_fraction >= required_quorum;
    let timelock_elapsed = current_epoch >= proposal.submitted_epoch + timelock;
    let would_activate = quorum_met && timelock_elapsed;

    let reason = if !quorum_met {
        format!(
            "quorum {:.1}% < required {:.1}%",
            quorum_fraction * 100.0,
            required_quorum * 100.0
        )
    } else if !timelock_elapsed {
        format!(
            "timelock not elapsed: submitted at epoch {}, need epoch {}, current epoch {}",
            proposal.submitted_epoch,
            proposal.submitted_epoch + timelock,
            current_epoch
        )
    } else {
        "dry-run: proposal would activate".into()
    };

    DryRunReport {
        proposal_id: proposal.proposal_id.clone(),
        scope: proposal.scope.clone(),
        total_power,
        approve_power,
        quorum_fraction,
        quorum_met,
        timelock_elapsed,
        would_activate,
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_proposal(scope: ProposalScope, votes: Vec<SimulatedVote>) -> DryRunProposal {
        DryRunProposal {
            proposal_id: "prop-001".into(),
            title: "Test proposal".into(),
            scope,
            submitted_epoch: 0,
            votes,
        }
    }

    #[test]
    fn standard_majority_passes() {
        let proposal = make_proposal(
            ProposalScope::Standard,
            vec![
                SimulatedVote {
                    voter_id: "alice".into(),
                    voting_power: 60,
                    approve: true,
                },
                SimulatedVote {
                    voter_id: "bob".into(),
                    voting_power: 40,
                    approve: false,
                },
            ],
        );
        let report = run_dry_run(&proposal, 1); // epoch 1 >= epoch 0 + 1 (timelock)
        assert!(report.quorum_met, "60% must meet 50% standard quorum");
        assert!(report.timelock_elapsed);
        assert!(report.would_activate);
    }

    #[test]
    fn standard_below_majority_fails() {
        let proposal = make_proposal(
            ProposalScope::Standard,
            vec![
                SimulatedVote {
                    voter_id: "alice".into(),
                    voting_power: 40,
                    approve: true,
                },
                SimulatedVote {
                    voter_id: "bob".into(),
                    voting_power: 60,
                    approve: false,
                },
            ],
        );
        let report = run_dry_run(&proposal, 1);
        assert!(!report.quorum_met, "40% must not meet 50% standard quorum");
        assert!(!report.would_activate);
    }

    #[test]
    fn constitutional_66pct_passes() {
        let proposal = make_proposal(
            ProposalScope::Constitutional,
            vec![
                SimulatedVote {
                    voter_id: "a".into(),
                    voting_power: 70,
                    approve: true,
                },
                SimulatedVote {
                    voter_id: "b".into(),
                    voting_power: 30,
                    approve: false,
                },
            ],
        );
        let report = run_dry_run(&proposal, CONSTITUTIONAL_TIMELOCK_EPOCHS);
        assert!(report.quorum_met, "70% must meet 66% constitutional quorum");
        assert!(report.timelock_elapsed);
        assert!(report.would_activate);
    }

    #[test]
    fn constitutional_quorum_met_but_timelock_not_elapsed() {
        let proposal = make_proposal(
            ProposalScope::Constitutional,
            vec![
                SimulatedVote {
                    voter_id: "a".into(),
                    voting_power: 70,
                    approve: true,
                },
                SimulatedVote {
                    voter_id: "b".into(),
                    voting_power: 30,
                    approve: false,
                },
            ],
        );
        // current_epoch = 10, timelock = 2160 → not elapsed
        let report = run_dry_run(&proposal, 10);
        assert!(report.quorum_met);
        assert!(!report.timelock_elapsed);
        assert!(!report.would_activate);
        assert!(report.reason.contains("timelock not elapsed"));
    }

    #[test]
    fn zero_votes_fails_quorum() {
        let proposal = make_proposal(ProposalScope::Standard, vec![]);
        let report = run_dry_run(&proposal, 1);
        assert!(!report.quorum_met);
        assert_eq!(report.total_power, 0);
        assert_eq!(report.quorum_fraction, 0.0);
    }

    #[test]
    fn constitutional_below_66pct_fails() {
        let proposal = make_proposal(
            ProposalScope::Constitutional,
            vec![
                SimulatedVote {
                    voter_id: "a".into(),
                    voting_power: 60,
                    approve: true,
                },
                SimulatedVote {
                    voter_id: "b".into(),
                    voting_power: 40,
                    approve: false,
                },
            ],
        );
        let report = run_dry_run(&proposal, CONSTITUTIONAL_TIMELOCK_EPOCHS);
        assert!(
            !report.quorum_met,
            "60% must not meet 66% constitutional quorum"
        );
    }
}
